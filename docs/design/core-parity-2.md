# Core parity 2: the session, tasks and system jobs at zenoh-pico's bytes, worst case

Status: design, 2026-11-30, base `6e0274026f`. It closes what the second closure analysis of the
size ledger's jobs found no step owns, for three jobs of the twin (`pico-api-coop-nostd`) and the
client (`pico-client-coop-nostd`): `session`, `tasks` and `system`. The steps with no unmet
prerequisite are built on this branch; nothing was built or measured by this note.

**Measured** means read from the explain reports of both cases at `6e0274026f` (the size ledger's
`explain-pico-api-coop-nostd.json` and `explain-pico-client-coop-nostd.json`), split into jobs by the
ledger's own owner rules (`jobs.wz`, `jobs.pico`, first match) as the closure analysis split them.
**Estimated** is every "after", "target" and "price". Bodies are named as the explain names them,
generics left out.

## 0. The bar, and how a job reaches it in the worst case

Each job's budget is zenoh-pico's bytes for the job times r, the bar over zenoh-pico's sum: r = 0.9946
for the twin, 0.9912 for the client (closure analysis, section 0). Parity in the worst case means:
every body that is left in the job after every step, each at the **high** end of its target, sums to
at most the budget. A step's range is not a promise; the target is a ceiling its rewritten bodies are
read against at the step's SHA, as edge-parity's job gate (E0) reads them.

To make that checkable, each job is split into the clusters zenoh-pico's own files make of it, each
cluster's ceiling is zenoh-pico's bytes for it times r, and every wz body of the job is put in one
cluster. A cluster whose wz bodies have no zenoh-pico counterpart in the job (X below) has a ceiling of
0: its bytes go with the structure that deletes them, or count against another cluster's margin.

| job | wz B today (api / client) | zenoh-pico B | budget B | worst after this note | margin, worst |
|---|---:|---:|---:|---:|---:|
| session | 167,726 / 43,728 | 54,576 / 27,795 | 54,281 / 27,550 | 48,037 / 21,173 | +6,244 / +6,377 |
| tasks | 28,087 / 10,690 | 10,534 / 4,104 | 10,477 / 4,068 | 8,000 / 3,450 | +2,477 / +618 |
| system | 25,954 / 5,599 | 4,403 / 3,008 | 4,379 / 2,981 | 4,150 / 2,650 | +229 / +331 |

The worst figures hold only if every step below lands at its target's high end or under it. The
margins are what is left for the estimates to be wrong in; the system job's is thin (section 3.4).

## 1. Session

### 1.1 zenoh-pico's session job, by cluster

zenoh-pico's session job is `src/session/*`, `src/net/*` and their headers, less the key matching
(the keyexpr job). Split by what each body does (symbol level for `primitives.c`, `session.h` and
`utils.h`, whose bodies serve several clusters):

| cluster | zenoh-pico files (api B) | api B | client B |
|---|---|---:|---:|
| A declared keys | `resource.c` 1,408; the declared-key map entries of `session.h` 643 | 2,051 | 1,654 |
| B declarations in, interest out | `interest.c` 5,537; `filtering.c`/`.h` 2,468; `matching.c`/`.h` 547; interest bodies of `session.h`/`utils.h` 1,669 | 10,221 | 7,864 |
| C receive and deliver | `rx.c` 1,217; `subscription.c`/`.h` 2,618; `sample.c`/`.h` 1,863; `encoding.c`/`.h` 1,137; `utils.c` 962; `loopback.c` 628; the rest 1,298 | 9,723 | 7,823 |
| D declare and put | `primitives.c` less its query and reply bodies 3,282; the rest 76 | 3,358 | 3,187 |
| E get, query, reply, token | `liveliness.c` (net 3,064, session 1,507); `primitives.c`'s query and reply bodies 3,131; `query.c` 2,013; `queryable.c`/`.h` 1,977; cancellation 1,724; `net/query.h`/`.c` 1,324; replies 831; the rest 1,642 | 17,213 | 1,489 |
| F session life | `net/session.c` 4,611; `weak_session.h` 4,352; `net/session.h` 746; the rest of `session.h`/`utils.h` 2,301 | 12,010 | 5,778 |
| **sum** | | **54,576** | **27,795** |

Where zenoh-pico's own bodies serve two of B, C and D (it registers a subscription in `subscription.c`,
caches it for interest in `interest.c` and sends it from `primitives.c`), wz splits the same work
otherwise (the entity row, its tell, its delivery). So B, C and D are held as one ceiling, **BCD**.

### 1.2 wz's session job, by cluster

Every wz body with session lines is put in the cluster of what it does: by its owning step where a
design owns it (closure analysis 1.1), by name where none does. Measured, from the body table (it reads
1,097 B over the ledger's 167,726 on the twin, because the ledger reads owners and the body table reads
bodies; the client's is 168 B over).

| cluster | wz bodies (owning step: session lines, api) | api B | client B |
|---|---|---:|---:|
| A | no step: the resolver (`resolve_declared_parts` 450, `resolve_parts` 386, `own_append` 183, `KeyexprOut::push_str` 242, `resolve_parts_apart` 86); the declared-key rows (`retraction_names` 411, `keyexpr_row_at` 147, `prefix_retraction` 86, `key_form` 75); the C objects' key holds (`SessionKeys::key` 361, `let_go_of_keyexpr` 230, `retain_keyexpr` 228); the key arena's maker (`KeySpace::key` 437, `LentKeys::shared` 327, `KeyStore::release` 252, `KeyMaker::key` 91) | 3,911 | 2,721 |
| BCD | L3-HAND 18,324; L3-ENTITY 15,556; L3-DELIVER 9,722; L3-PUT 5,336; E-tell 4,370; no step: the sample view 4,104, the remote declarations 2,322, the interest staging 645 | 60,379 | 18,837 |
| E | U6 23,340; U2's door lines 4,575; no step: `hand_history`'s closure 1,670, `answer`'s closure 787, `SessionTables::end_leg` 373, `cut_short` 92 and the small bodies | 31,917 | 1,276 |
| F | U1-S1 30,221; U1-R1 11,668; U1-P 9,283; L3-LEFT 2,988; U2-OPEN 702; no step: the tickers 500, the face sets' glue, `last_placed`'s session lines, `write_text` and the small bodies 4,718 | 60,080 | 19,845 |
| X | GROUP 7,194; U4 3,794; EDGE-C 864; L2 467; the rest 217 | 12,536 | 1,217 |
| **sum** | | **168,823** | **43,896** |

The excess is not where the closure analysis left it: cluster F alone is 48,070 B over its counterpart
on the twin and 14,067 on the client, more than the "no step" cluster and U6 together. F is where U1
S1, R1 and P rewrite at 1.3 to 2.5x.

### 1.3 Ceilings and targets

| cluster | ceiling api / client (B) | target, high / low, api | target, high / low, client | owning steps |
|---|---:|---:|---:|---|
| A | 2,040 / 1,639 | 1,900 / 1,300 | 1,580 / 1,100 | CP-A1 to CP-A4 (section 1.4) |
| BCD | 23,176 / 18,708 | 22,087 / 14,447 | 13,097 / 8,926 | L3 as designed; CP-B1; CP-C1 to CP-C3 |
| E | 17,120 / 1,476 | 13,700 / 10,400 | 1,276 / 900 | CP-E1 to CP-E5 (replace U6) |
| F | 11,945 / 5,727 | 9,050 / 5,700 | 4,920 / 3,230 | CP-F1 to CP-F3 (tighten U1 R1, S1, P) |
| X | 0 / 0 | 1,300 / 500 | 300 / 100 | GROUP, U4, edge C3, L2 (their own steps) |
| **session** | **54,281 / 27,550** | **48,037 / 32,347** | **21,173 / 14,256** | |

The client's X is L2's session lines (1,042) and two small bodies; they go to the unicast job with L2.

BCD at its high end keeps L3's own worst (15,220 of session lines: HAND 3,150, DELIVER 5,520, ENTITY
5,050, PUT 1,500), which is above zenoh-pico's C plus D (13,081). It is not tightened here: wz's B (the tell,
the remote declarations and the interest staging, 7,337 today and 4,967 after CP-B1) sits 5,254 B under
zenoh-pico's B, which pays for L3's 2,139 over C and D inside BCD. The client's L3 bodies already sit under their counterparts.

### 1.4 A: declared keys

**zenoh-pico.** A key on the wire is an id and a suffix. `_z_get_keyexpr_from_wireexpr` takes the
session lock, picks the declared-resource list by the mapping bit (the session's own list or the
peer's), finds the id by a walk of that list (`_z_get_resource_by_id_inner`, 73 B) and concatenates
the suffix (`_z_string_concat`, heap). `_z_register_resource_inner` resolves a declared scope by the
same walk (the declaring message carries no mapping bit; it reads the peer's list), refcounts a key
already declared and pushes a row otherwise; `_z_unregister_resource` drops the count. Rows are
`_z_resource_t` { key, id, refcount } in a singly linked list. Strings are the C library's heap,
uncounted in this job.

**wz today (3,911 B twin, 2,721 B client).**
- The resolver is two rule bodies, `resolve_parts` (the mapping bit read off the variant) and
  `resolve_declared_parts` (the declared scope read in both spaces, refused where they disagree),
  each generic over three storage policies, plus `resolve_parts_apart`, `own_append` and the
  `KeyexprOut` impls reached by a `dyn` call per push. The two rule bodies share their first half
  (id 0 is the suffix; our space copied into `out`; the shared dictionary for an id no space holds)
  and differ in one comparison: 450 + 386 B for one rule and a flag.
- The declared-key rows are read four ways: the retraction's names (`retraction_names`,
  `wire_form`), the row by handle (`keyexpr_row_at`), the form a key is declared under (`key_form`)
  and the prefix's retraction (`prefix_retraction`).
- The C ABI's objects hold keys through the engine's `SessionKeys` and `KeyHolds` traits: three
  bodies for take, retain and let go.
- The key arena is a first-fit allocator with coalescing, written for the no-heap build:
  `KeySpace::key` (take and write), `LentKeys::shared` (the walk for a held text, then a take),
  `KeyStore::release` (give back and merge). zenoh-pico's counterpart is `malloc`, counted in the
  heap job; this one is counted here.

**Where the excess is.** Two rule bodies for one rule; four readers of one row; three bodies for a
count's plus and minus; and an allocator in the session job.

**Target.**
- One resolution rule body: `resolve_parts(Space::{Peer, Own, Declared}, ..)`. The declared scope is
  the third arm of the same body: the peer's literal and ours both read, refused where they differ.
  Every entry (the owned, lent and viewed forms, the plain parts, the declared forms) calls it.
- One compose buffer: the resolver writes into the session's one compose row by its concrete type,
  not through `dyn KeyexprOut`; the region policy fixes which row that is.
- One read of a declared-key row (`Keyexprs::named(row) -> (id, text, holds)`): the retraction, the
  wire form and the prefix are fields of what it answers.
- One key maker and one hold: `KeySpace::make(text, share)` (the walk for a held text only where
  `share`), `KeySpace::release`; the C objects' holds are `hold(key, +1/-1)` on the session's lock.

| body after | api high / low | client high / low | zenoh-pico counterpart |
|---|---:|---:|---|
| `resolve_parts`, three arms, one buffer type | 700 / 500 | 600 / 450 | `_z_get_keyexpr_from_wireexpr` and its inner, 130 |
| `Keyexprs::named` and the row's bind and unbind | 400 / 300 | 300 / 200 | `_z_register_resource_inner`, `_z_unregister_resource`, 254 |
| the C objects' hold | 250 / 200 | 200 / 150 | `_z_keyexpr_copy`/`_clear` (keyexpr job) |
| `KeySpace::make`, `release` (take, write, walk, give back) | 550 / 300 | 480 / 300 | `malloc`, `free` (heap job) |
| **A** | **1,900 / 1,300** | **1,580 / 1,100** | 2,051 / 1,654 |

Steps: CP-A1 (one rule), CP-A2 (one row read), CP-A3 (one maker and one hold), CP-A4 (one buffer).
Today's 3,911 B less the four steps' prices is 1,861 at the worst end and 1,211 at the best.

### 1.5 B: the tell, remote declarations and interest

**zenoh-pico.** A declaration goes out once per peer through `_z_interest_send_decl_<kind>` (one body
per kind, about 630 B each, four kinds), and to a peer that sends an interest through
`_z_interest_process_interest`, which walks the session's declarations of the kinds asked and sends
each (`_z_interest_replay_declare` 254, `_z_interest_send_declare_final` 204). A peer's declarations
coming in are cached for the interests that asked for them (`_z_interest_process_declares` 578,
`_undeclares` 470), and the write filter (`filtering.c`) and matching status read them.

**wz today.** The tell is entity-machine E1's: `Core::announce_row` 1,636, `retract_at` 1,095,
`tell_in_one_lap` 958 and the replay's sends, the last instantiated once per link kind (1,774, 788 and
1,335 B whole for the three `SendTo` sinks): 4,370 session lines of 7,932. The remote declarations
(`RemoteDeclTable::dispatch_record_with_local` 802, `apply_undeclared` 249, `RemoteDeclPeer::reaches`
191 and `bind` 145, `PeerDeclarations::declares` 226, `read_matching` 319, the face plane's reports)
and `InterestSide::stage_concrete_chain` 645 have no step: 2,967 B, under zenoh-pico's 4,400 for the
same work (process declares, undeclares, interest, filter and matching).

**Where the excess is.** The tell is generic over the link's send sink, so each link kind carries a copy
of the walk, and the announce and the retract are two walks where zenoh-pico has one send per kind.

**Target.** One tell: `tell(row, change, faces: &mut dyn SendTo)`, non-generic, one walk of the face
rows that the row's reach and the face's interest admit, the declaration written once per face (the
kind is a field of the row, not a body). E1's -600 to -2,300 is replaced by: E-tell's session lines
4,370 to 2,000 / 1,200 (client 1,486 to 700 / 400). The remote declarations stay as they are: no
step is needed for the ceiling.

Step: CP-B1.

### 1.6 C: the sample view and the values a sample carries

**zenoh-pico.** `_z_trigger_subscriptions_impl` builds one `_z_sample_t` (key, payload, encoding,
timestamp, qos, attachment, source info) on the stack from the decoded message and calls each
matching subscription's callback with it; `_z_sample_copy`/`_move`/`_duplicate` (1,169 B) exist for
the channels and the user's copies. The encoding is an id and a schema slice; the parameters of a
selector are read by `_z_query_params` at the door.

**wz today (4,104 B twin, 533 B client, no step).** `SampleRef::of` 614 and
`query::in_place::lent_projection` 802 both project a record onto a view; `SampleView`'s readers
(`encoding` 203, `timestamp` 109, `encoding_parts` 66, `payload_shared_owned` 63) and
`raw_sample_call` 238 read it again; `has_param` 513 is a second walk of a selector's parameters
beside `param_value` (603, U4's); the encoding hint (`ref_from_bytes` 320, `z_encoding_to_string` 101),
the qos (`PublisherQos::apply` 139, deleted since by DS-6 of `docs/size/steps/one-filtered-declaration.md`;
`QosLevels::apply` 98, `push_metadata` 131) and the source and
responder extensions (`decode_source_info_payload` 197, `decode_responder_ext_body` 100) are each read
by a body of their own.

**Target.**
- One parameter walk: `has_param(p, k)` is `param_value(p, k).is_some()` (CP-C1).
- One projection: the receive writes a `SampleRef` once from the record's marks (L3 H2's reader
  marks), and every view is a field read of it; `lent_projection` is that projection for a query
  (CP-C2).
- One read of a message's extensions: the qos, source info and responder are fields of the
  extension view the codec already lends (CP-C3).

| body after | api high / low | client high / low |
|---|---:|---:|
| the projection and its field reads | 1,000 / 700 | 300 / 250 |
| extensions, encoding and qos | 700 / 450 | 133 / 100 |
| the rest | 200 / 150 | 100 / 50 |
| **sample view** | **1,900 / 1,300** | **533 / 400** |

Steps: CP-C1, CP-C2, CP-C3.

### 1.7 E: gets, queries, replies and tokens (tightens U6)

**zenoh-pico.** A get is a pending-query row (`_z_pending_query_t`: id, key, target, consolidation,
callback, timeout) registered under the session lock (`_z_unsafe_register_pending_query` 49) and one
Request sent (`_z_query` 829). A reply finds the row by id, consolidates against the row's replies
and calls the callback (`_z_trigger_query_reply_partial` and its inner, 700); the final or the timeout
drops the row (`_z_trigger_query_reply_final` 154, `_z_pending_query_process_timeout`). A query in
calls each matching queryable with a `_z_query_t` (`net/query.h`, `net/query.c`, 1,324); a reply out
is `_z_send_reply` 517 or `_err` 171. Tokens are entities; a liveliness subscriber's history is one
walk of the remote tokens (`_z_liveliness_subscription_trigger_history` 231); the liveliness get is a
pending query of its own kind.

**wz today (31,917 B twin; 1,276 client).** U6 owns 23,340: `SessionEngine::get_on_wire` 4,505,
`make_get_call` 1,161, `registry::admit_to` 1,148, the face sink's two closures 2,178, `hold_leg` 950,
`HeldReply::fill` 852, two resolutions 1,116, `keep_query` 653, `cancel_fan` 557,
`QueryResponder::stage` 547, `stage_reply` 526, `begin_get` 521, the five `ReplyOut::reply_keyed_*` 890.
U2's door lines 4,575. No step: `hand_history`'s closure 1,670, `answer`'s closure 787, `end_leg` 373.
U6's own range leaves 13,156 to 17,484 of its session lines.

**Where the excess is.** A get is held in four places (the registry's legs, the session table's row,
the face sink's per-face state and the cancellation fan), each with its own admit, end and forget; a
reply out is five writers keyed by what the reply carries; the history and the answer are closures
generic over the engine, so each carries the engine's lock and set walks.

**Target, one owner per fact.**
- **The get is one row** of the session's gets, with its legs a column of face places: begin writes the
  row and sends one Request per leg; a reply admits by (row, face), consolidates in the row and is
  handed to the callback through the row's latch; a final ends a leg, the last ends the row; the due
  time is the row's column read by the session's bookkeeping (CP-E1).
- **Replies in** are one admit body; **replies out** one writer, `reply(kind, key, value)` (CP-E2).
- **A query in** is one query row, its answer the reply writer (CP-E3).
- **Tokens** are entity rows of kind token; the peers' tokens are rows of the remote declarations
  (B); a liveliness subscriber's history is one walk of those rows (CP-E4).
- **Cancellation** cancels the row; the fan is gone (CP-E5).

| body after | api high / low | zenoh-pico counterpart (B) |
|---|---:|---|
| the get row: begin, legs, send, due, end | 1,600 / 1,200 | `_z_query`, pending-query register, final, timeout: about 1,300 |
| replies in: admit, consolidate, hand | 1,700 / 1,300 | reply partial and inner, `reply.c`: 1,540 |
| replies out: one writer | 700 / 500 | `_z_send_reply`, `_err`: 688 |
| the query row | 1,300 / 900 | `net/query.h`, `net/query.c`: 1,324 |
| tokens and liveliness: rows, history, get | 3,500 / 2,600 | `net/liveliness.c`, `session/liveliness.c`: 4,671 |
| cancellation of a row | 900 / 600 | `cancellation.c`/`.h`: 1,724 |
| the doors' session lines (the get door, the querier) | 1,200 / 800 | in the doors |
| the rest (ids, resolutions through A, small bodies) | 2,800 / 2,500 | |
| **E** | **13,700 / 10,400** | 17,213 |

The client has no get, query or token (1,489 B of zenoh-pico's are its queryable and cancellation
remnants); its 1,276 B are U2's door lines and stay.

Steps: CP-E1 to CP-E5. They replace U6-1 to U6-5.

CP-E5's remainder (a token joined, left and told by one body each) read -88 B api, -56 B pdef and 0 nostd, where -200 to -300 was expected: the three bodies it made (205 B api) took back about two thirds of what its callers gave up.

### 1.8 F: the session's life and the pump's session half (tightens U1 R1, S1, P)

**zenoh-pico.** `_z_open` (558) reads the config and opens the transport by its locators
(`_z_open_locators*`, `_z_open_connect_locator`, `_z_open_bind_listener`: 2,517), then starts the
tasks (`_zp_start_transport_tasks` 357). The session is one `_z_session_t` behind one mutex, reached
from the doors through a weak reference upgraded at each call (`weak_session.h`, 4,352 B inlined
into the doors' bodies). The transport's life (handshake, lease, keep-alive) is the unicast and tasks
jobs', not this one's. `_z_info` 178.

**wz today (60,080 B twin, 19,845 client).** U1 S1's 30,221 session lines are the engine's pump:
`read_faces` 8,613, `drive_link` 4,035, `face_turn` 3,661, `SessionDrive::close` 3,336, `open_links`
2,788, `link_wait` 1,869, `place_link_session` 1,069, `batch_door` 917. U1 R1's 11,668 are the lent
open (`OpenRegions` 4,617, `lend_session` 3,190, `Registry::init_at` 2,130, `DirectFaces::lent_in`
702). U1 P's 9,283 are the port trait's bodies (`declare_entity` 3,205, `declare_filtered` 1,176,
`next_peer` 882, `acquire_keyexpr` 1,071). U1's own ranges leave 11,531 to 17,952 of S1's session
lines, 2,301 to 4,978 of R1's and 2,204 to 5,036 of P's: 16,036 to 27,966, against a cluster whose
counterpart is 12,010.

**Where the excess is.** The pump keeps the face's life in the session job: each face is stepped by
`face_turn`, driven by `drive_link`, read by `read_faces`, each a generic body over the engine that
carries the engine's lock, its face sets and its `LinkSupervisor` record of the face. The life itself
is L2's (`link_life::carry`); what the engine adds is a second and third record of the face and the
walks that keep them in step. The open lends every table at run time where the region plan is known at
build time. The port trait translates every door into the engine's vocabulary through a body of its own.

**Target.** U1's `SessionState::look`, `FaceRead::walk` and `close` as written in its section 3.3, held
to these ceilings, with the face's life in L2 and the face's one record the face row:

| body after | api high / low | client high / low | zenoh-pico counterpart |
|---|---:|---:|---|
| the open over the const region plan: place the region, write face row 0 | 2,400 / 1,600 | 900 / 600 | `_z_open`, locators, listener, tasks: 3,432 |
| `close`: a Close on each face, retire every row | 700 / 450 | 400 / 250 | in `_z_open`'s rest and the doors |
| `look`: one input told to the face's life, effects through `FaceIo` | 1,600 / 1,000 | 1,200 / 800 | the life is unicast's (`_z_unicast_handle_transport_message`) |
| `walk`'s session side: the hand, the owed calls, `Resume` | 900 / 600 | 500 / 300 | `_z_handle_network_message` (C) |
| the doors' entry after the port trait (P7) | 1,500 / 900 | 1,200 / 800 | `weak_session.h`: 4,352 |
| the bookkeeping: the tickers and gets' due as the session's due | 400 / 250 | 150 / 100 | the executor's timed futures (tasks) |
| the face set: one walk of the face rows | 300 / 200 | 0 / 0 | the peers list |
| zid, info, entity ids | 300 / 200 | 200 / 150 | `_z_info`, `_z_session_generate_zid`: 202 |
| L3 L1 to L3's leftovers (L3's own steps) | 650 / 300 | 250 / 150 | |
| the open door's session lines (U2 S1) | 300 / 200 | 120 / 80 | |
| **F** | **9,050 / 5,700** | **4,920 / 3,230** | 12,010 / 5,778 |

Steps: CP-F1 (replaces U1 R1's range), CP-F2 (replaces S1's), CP-F3 (replaces P1 and P2).

### 1.9 X: session lines with no counterpart in zenoh-pico's session job

GROUP's 7,194 (the group's own pump, `Connectivity::declare`'s group lines, `open_group`'s session
lines), U4's 3,794 (the advanced host's lodges), EDGE-C's 864 and L2's 467. Their ceiling in this job
is 0, and each owning design already deletes most of them: the group as a face row is stepped by the
same `look` and `walk` (U1 B2, group-face G4), advanced calls the doors (U4), `link_of_row` becomes a
view (edge C3), L2's lines are unicast's. This note counts 1,300 / 500 left (a group kind's arm in
`look`, the advanced host's one call) and does not step them.

## 2. Tasks

### 2.1 zenoh-pico

Tasks are futures of one executor (`executor.c` 1,073; the multi-thread build runs it on a background
thread, `background_executor.c` 3,160). The read task (`_zp_unicast_read` 265,
`_z_unicast_process_messages` 332, the peer read and the remaining-data state, `read.c` 2,223) waits
readable on every peer socket (`_z_unicast_wait_peer_event`, an iterator over the peer list) and walks
each batch. The lease task (`_zp_unicast_lease_task_fn` 177) and keep-alive task (162) are timed
futures that read a peer's `_received` flag and send a KeepAlive; `_zp_unicast_failed_result` (327)
closes and reports. Client: 4,104 B, the executor with no background thread.

### 2.2 wz today (28,087 B twin, 10,690 client), by owner

| owner | api B | client B | what it is |
|---|---:|---:|---|
| `wz_runtime_coop::faces` | 13,755 | 2,556 | `LinkSupervisor`: a second record of every face, its sites and wires |
| `wz_session_core::drive` | 3,726 | 3,464 | L2's in-place receive, instantiated once per (runtime, clock, sink, peers): four instances in each case |
| `wz_runtime_coop::transport::state` | 3,315 | 511 | `open_group` 1,064, `link_wait` 511, `next_up_face` 302, `get_on_wire` 290 |
| `wz_session_core::driver_loop` | 2,671 | 972 | the record walk's sink, `take_record` |
| `wz_session_core::due_word` | 1,457 | 581 | a face's due as an atomic word |
| `tx_lease`, `tx_deadline` | 1,229 | 971 | the send's batch lease and its deadline |
| `session_drive`, `transport_timers`, `lease` | 1,420 | 1,256 | `step_pump`, the timers |

**Where the excess is.** The supervisor is the excess: 13,755 B, more than zenoh-pico's whole job,
whose counterpart is a walk of the peer list. The second is the L2 receive's four instances: the twin
reads one sink and one peer form per link kind, and the client carries `ReadSink` and `DirectSink` and
`OnePeer` instances of the same walk (1,364 + 671 + 505 + 274 B of tasks lines).

### 2.3 Target

| body after | api high / low | client high / low | zenoh-pico counterpart |
|---|---:|---:|---|
| the pump's wait over the face rows, each row's deadline a column; read each ready face | 1,500 / 900 | 500 / 300 | the peer wait and read of `read.c` |
| the batch walk: one instance of L2's receive over `&mut dyn EventSink` | 2,200 / 1,500 | 1,300 / 900 | `_z_unicast_process_messages` and the remaining-data state |
| due work: lease, keep-alive, dial again, each a face row's due | 1,100 / 700 | 600 / 400 | `lease.c`: 1,089 / 626 |
| the read task: start, stop, join, one wait | 800 / 400 | 0 / 0 | the background executor's run and spawn |
| the send's lease and deadline, one body | 600 / 400 | 400 / 250 | none in the job |
| the record walk | 900 / 500 | 500 / 300 | |
| the due word as the row's column | 300 / 150 | 150 / 100 | `_received`, `_transmitted` |
| the group's read and lease as a group row's due | 600 / 300 | 0 / 0 | the multicast task functions: 361 |
| **tasks** | **8,000 / 4,850** | **3,450 / 2,250** | 10,534 / 4,104 |

Edge-parity's target (5,500 / 9,400) is tightened at its high end by 1,400 B; its condition stands:
`LinkSupervisor`, `FaceSite`, `FaceAt` and `Wire` are deleted, not rewritten (U1 S1, K3b). The client
runs no read task: `zp_read` and `zp_spin_once` call the pump's one loop in line.

Steps: CP-T1 to CP-T5.

## 3. System and the lock

### 3.1 zenoh-pico

`system/unix/system.c` (2,655 / 1,876) wraps the C library's mutex, condition variable, thread,
clocks, random and sleep; `platform.c` (313) the exported shells; atomics 318. Each take and release
is a call of `_z_mutex_lock` and `_z_mutex_unlock`, whose call instruction is its caller's bytes.

### 3.2 wz today (25,954 B twin, 5,599 client), by owner

| owner | api B | client B | what it is |
|---|---:|---:|---|
| `wz_host_sync` | 10,281 | 1,423 | `RawLock`'s take and release inlined into about 89 bodies |
| `wz_host_sync::in_place` | 3,129 | 375 | the typed `Mutex`'s guard inlined into about 75 bodies |
| `wz_capi_pico::os::no_std_host` | 3,721 | 1,025 | the allocator's glue at every allocation (edge Y1) |
| `wz_runtime_coop::cs`, `wz_session_core::runtime_cell` | 3,375 | 421 | the supervisor's critical sections, the faces' words |
| `portable_atomic`, `alloc::sync`, `core::sync::atomic` | 1,671 | 441 | `Arc` drops, the faces' atomics |
| platform and clock (`os::unix`, `platform`, `wz_runtime_posix`, `time`, `timer`, `sync`) | 2,541 | 1,511 | at parity with `system.c` |
| host waits (`wz_host_sync::unix` and the small bodies) | 1,036 | 343 | futex wait and wake, `sleep_us` |

TD4 makes the doors' holds called (D1 to D6, -3,200 to -6,200), edge Y1 the allocator's glue, Y2 the
read's holds after U1 S1, Y3 the client's one-thread lock. The sites no step names: the planes' locks
(`CoopLocks`, the face plane's and the query plane's), the engine's own takes off the receive
(`CoreLock` outside the read, the hand-back's count, the read-slot rooms), the group's
(`wz_session_mcu::group_drive`) and advanced's (`wz_ext_pubsub`).

### 3.3 Target

**Every lock site is a call, except the receive's named sites.** A take is `lock_called` and a
release `unlock_called` (`wz_host_sync::RawLock`, both already one body each); the in-line form stays
only at the sites the receive's instruction count names (`ir-receive.md`), which after U1 S1 are the
face's read slot and the session per record handed (edge Y2). Every rewritten body of every step in this
note and in U1, U6, GROUP and U4 takes the called form; that is part of each body's target above.

| body after | api high / low | client high / low | zenoh-pico counterpart |
|---|---:|---:|---|
| the lock's bodies: take, release, contended, wake; the condition variable; the parker | 900 / 600 | 250 / 150 | `system.c`'s mutex and condvar |
| the host's waits and sleep | 350 / 250 | 150 / 100 | the C library's |
| platform doors and the clock | 2,000 / 1,700 | 1,700 / 1,400 | `system.c`'s clocks, random, sleep; `platform.c`; `sleep.h` |
| the allocator's glue, out of line | 300 / 200 | 300 / 200 | `malloc`'s call |
| atomics and shared counts left | 300 / 150 | 150 / 100 | `atomic.c`/`.h`: 318 / 161 |
| the receive's in-line sites | 150 / 0 | 0 / 0 | |
| the critical sections and words left | 150 / 0 | 100 / 50 | |
| **system** | **4,150 / 2,900** | **2,650 / 2,000** | 4,403 / 3,008 |

### 3.4 What the thin margin depends on

The twin's margin at the high end is 229 B. It holds only if (a) every site outside the receive's named
ones is a call, the call instruction counted in its caller's job (as zenoh-pico's are), and (b) the
critical sections and the words of `cs` and `runtime_cell` go with the supervisor (U1 K3b), not into
the face rows as atomics. A step that keeps an in-line take outside the receive's sites, or puts an
atomic word per face back, has to pay for it in the same commit.

## 4. Steps

Each step is one commit, deletes the bodies it replaces in the same commit, keeps every existing test
and adds the tests named. "Lines" are a job's owner lines on the explain report at the step's SHA; a
step whose job figure does not fall by at least half its low estimate is read by line before the next.
A prerequisite on a branch that is not merged (`u1-core-1130`, `l3-parity-1130`, `td4-lock-1130`) is
unmet: those branches edit the same files.

| step | change | files | prerequisite | est. B, api / client | tests |
|---|---|---|---|---:|---|
| **CP-A1** | one resolution rule: `resolve_declared_parts` becomes the `Space::Declared` arm of `resolve_parts`; every declared entry calls it; `resolve_parts_in` reads the bit without the arm | `wz-session-core/src/wireexpr_resolve.rs` | none | session -350 / -450; client -20 / +60 | a declared scope only the peer knows resolves as an `M=1` reference to it does, one only we know as an `M=0` one, with a suffix composed and without; both known and agreeing binds, disagreeing refuses (the existing test) |
| **CP-C1** | one parameter walk: `has_param` is `param_value(..).is_some()` | `wz-session-core/src/selector_params.rs` | none | session -480 / -500; client 0 | a table of selectors: `has_param` answers whether `param_value` finds the key, for a bare flag, a key with a value, an empty value, trailing separators, an empty list, a key that is a prefix of another and a key named only as a value |
| **CP-Y1** | the planes' locks called: `CoopLocks::with` takes `lock_called` | `wz-capi-coop/src/engine.rs` | none | system -150 / -400; callers +20 / +60 | the plane lock test holds the value its maker wrote through `with`; a `with` that panics in a `std` build leaves the lock poisoned and still handed out, as `MutexGuard` does |
| CP-A2 | one read of a declared-key row, `Keyexprs::named`; `retraction_names`, `wire_form`, `keyexpr_row_at`, `key_form`, `prefix_retraction` read its fields | `session_tables.rs`, `wz-capi-coop/src/engine.rs` | L3 E1 (the entity rows it reads) | session -300 / -450; client -150 / -250 | the retraction tests of `session_tables` (as announced, named, by id); a row's wire form with and without a declared prefix |
| CP-A3 | one key maker and one hold: `KeySpace::make(text, share)` and `release`; `LentKeys`'s `key` and `shared` call it; the C objects' `hold(key, +1/-1)`; `SessionKeys` and `KeyHolds` go | `key_arena.rs`, `wz-capi-coop/src/engine.rs` | CP-F3 (P7: `KeyHolds` leaves the engine) | session -1,100 / -1,400; client -900 / -1,100 | `tests/held_keys.rs` unchanged; a shared text takes no second block, a refused key takes nothing and is counted, a release of the last holder merges both free neighbours |
| CP-A4 | one compose buffer: the resolver writes the session's compose row by its type, `dyn KeyexprOut` goes | `wireexpr_resolve.rs`, `region.rs` | CP-F1 (the region plan fixes the row) | session -300 / -400; client -200 / -300 | the bounded-space tests; a key past the row refused with `KeyexprPastBound` and counted where its message is |
| CP-B1 | one tell over `&mut dyn SendTo`: announce, retract and replay one walk of the face rows, non-generic; replaces entity-machine E1 | `wz-capi-coop/src/engine/told.rs`, `replay.rs` | U1 K4, L3 E1 | session -2,370 / -3,170; client -786 / -1,086 | `tests/round.rs` and the replay tests: an interest answered with every declaration of its kinds, then the final; a retraction told to every face that was told the declaration, once; a face that joins after is told by the replay alone |
| CP-C2 | one projection: `SampleRef` written once by the receive; `lent_projection` its query form; `SampleView`'s readers field reads | `sink.rs`, `query/in_place.rs`, `wz-capi-port` | L3 H1, H2 | session -1,300 / -1,800; client -100 / -130 | `tests/direct_receive.rs` unchanged; a sample's every field read off the view equals the record's, with and without encoding, timestamp, attachment and source info |
| CP-C3 | one read of a message's extensions: qos, source info, responder as fields of the lent extension view | `publish_options.rs`, `sample.rs`, `reply.rs`, `encoding_hint.rs` | L3 H2 | session -400 / -600; client -50 / -100 | the extension tests of each reader; an unknown extension with the M bit refuses the message, without it is skipped |
| CP-E1 | the get one row with its legs a column of face places: begin, admit, end, due; the registry's legs, `end_legs_of`, the face sink's state go | `session_tables.rs`, `get_legs.rs`, `wz-capi-coop/src/engine/get.rs`, `registry.rs` | U1 S1, U2 G1 | session -9,500 / -11,000 | `tests/get.rs` unchanged; a get to two faces ends after both finals; a face lost mid-get ends its leg; the timeout ends the row and calls the drop once |
| CP-E2 | replies one admit and one writer `reply(kind, key, value)`; the five `reply_keyed_*` go | `query_sink.rs`, `reply_hold.rs`, `reply_stage.rs` | CP-E1, L3 H2 | session -2,700 / -2,900 | the reply tests per kind (put, delete, error), with and without attachment, timestamp and source info |
| CP-E3 | a query in one row, answered by CP-E2's writer; `keep_query`, `QueryResponder::stage`, `answer`'s closure go | `query.rs`, `wz-capi-coop/src/engine/queries.rs` | CP-E2, L3 D1 | session -700 / -1,000 | `tests/queryable.rs` unchanged; a query kept past its callback and answered later; a dropped query sends its final once |
| CP-E4 | tokens as entity rows; the peers' tokens rows of the remote declarations; history one walk of them; `hand_history`'s closure, `PeerTokens` go | `declare/liveliness*.rs`, `wz-capi-coop/src/engine/liveliness.rs` | L3 E1, CP-B1 | session -1,000 / -1,800 | `tests/liveliness.rs` unchanged; history given to a subscriber declared after two tokens, none twice; a token lost with its face retracted once |
| CP-E5 | cancellation cancels the get row; `CancellableFan`, `cancel_fan` go | `wz-capi-port/src/cancellation.rs` | CP-E1, TD4 merged | session -900 / -1,200 | the cancellation tests: cancel before the first reply, after it, and twice |
| CP-F1 | the open over the const region plan at the targets of 1.8 (replaces U1 R1's range) | `wz-capi-coop/src/arena.rs`, `region.rs`, `engine.rs` | U1 K1 to K4 merged | session -9,200 / -10,000; client -4,500 / -4,800 | `tests/arena.rs`, `tests/region.rs` unchanged; an open refused for room leaves nothing held |
| CP-F2 | `look`, `walk` and `close` at the targets of 1.8 (replaces U1 S1's range); the pump's second and third records of a face, its face-set glue and `Tickers` go; a ticker's due is the session's (`due_us`) | `engine.rs`, `engine/direct.rs`, `engine/ticker.rs`, `wz-runtime-coop/src/faces.rs` | CP-F1, U1 K3b | session -30,700 / -32,200; client -7,300 / -8,000 | U1 section 7's tests; `tests/direct_receive.rs`, `tests/congestion.rs`, `tests/listen.rs` unchanged |
| CP-F3 | the doors call the core's inherent methods (P7); the port trait's bodies go (replaces U1 P1, P2); E's door lines (4,575) to 1,200 | `wz-capi-pico`, `wz-capi-port`, `engine.rs` | CP-F2 | session -11,100 / -12,000; client -3,200 / -3,600 | every door's existing tests; a door reached with the session closed answers its closed code |
| CP-T1 | L2's in-place receive one instance over `&mut dyn EventSink` and one peer form | `wz-session-core/src/drive.rs`, `driver_loop.rs` | `u1-core-1130` merged (it edits `drive.rs`) | tasks -1,500 / -2,200; client -2,150 / -2,550 | the receive tests of `drive` and `tests/direct_receive.rs`; a fragmented message across two batches; the receive count of `ir-receive.md` within 1 % |
| CP-T2 | the pump's wait over the face rows with deadline columns; `LinkSupervisor`, `FaceSite`, `FaceAt`, `Wire` deleted | `wz-runtime-coop/src/faces.rs`, `engine/direct.rs` | CP-F2 (with U1 K3b) | tasks -13,400 / -14,400; system -2,500 / -3,000; client -3,200 / -3,600 | `tests/listen.rs`, `tests/one_face.rs`; two faces read on two threads at once; a due face looked at without a read |
| CP-T3 | the read task one body (edge K1 at 800 B) | `engine.rs` | CP-T2 | tasks -800 / -1,200 | edge K1's tests |
| CP-T4 | the send's lease and deadline one body | `tx_lease.rs`, `tx_deadline.rs` | L2 TR (it rewrites the send) | tasks -600 / -800; client -550 / -700 | the lease and deadline tests; a send past its deadline refused with the batch left whole |
| CP-T5 | a face's due the face row's column; `due_word` goes | `due_word.rs`, `face_row.rs` | CP-T2 | tasks -1,150 / -1,300; client -430 / -480 | a due written under the session lock read by the pump without it |
| CP-Y2 | the engine's takes off the receive called: `CoreLock::lock` and its guard's release outside the read's sites, the hand-back count, the read-slot rooms (merges edge Y2) | `engine.rs`, `engine/direct.rs` | CP-F2 | system -1,700 / -2,600 | the receive count of `ir-receive.md` within 1 %; the lock's tests |
| CP-Y3 | the group's and advanced's takes called | `wz-session-mcu/src/group_drive`, `wz-ext-pubsub` | GROUP G4, U4 | system -1,500 / -2,300 | their existing tests |

Not stepped here and already designed: L3 (HAND, DELIVER, ENTITY, PUT, LEFT) as written; TD4 D1 to D6;
edge Y1 and Y3; GROUP and U4 for the X cluster.

## 5. Summary

| cluster | wz B (api / client) | zenoh-pico B | target B, high (api / client) | steps | prerequisite | worst-case margin (api / client) |
|---|---:|---:|---:|---|---|---:|
| session A, declared keys | 3,911 / 2,721 | 2,051 / 1,654 | 1,900 / 1,580 | CP-A1 to A4 | A1 none; A2 L3 E1; A3 CP-F3; A4 CP-F1 | +140 / +59 |
| session BCD, rows | 60,379 / 18,837 | 23,302 / 18,874 | 22,087 / 13,097 | L3; CP-B1, C1 to C3 | C1 none; B1 U1 K4, L3 E1; C2, C3 L3 H1/H2 | +1,089 / +5,611 |
| session E, gets and tokens | 31,917 / 1,276 | 17,213 / 1,489 | 13,700 / 1,276 | CP-E1 to E5 | U1 S1, U2 G1, L3 H2/D1/E1 | +3,420 / +200 |
| session F, life and pump | 60,080 / 19,845 | 12,010 / 5,778 | 9,050 / 4,920 | CP-F1 to F3 | U1 K1 to K4 merged | +2,895 / +807 |
| session X | 12,536 / 1,217 | 0 / 0 | 1,300 / 300 | GROUP, U4, edge C3, L2 | theirs | -1,300 / -300 |
| **session** | 167,726 / 43,728 | 54,576 / 27,795 | 48,037 / 21,173 | | | **+6,244 / +6,377** |
| **tasks** | 28,087 / 10,690 | 10,534 / 4,104 | 8,000 / 3,450 | CP-T1 to T5 | u1 merged; CP-F2; L2 TR | **+2,477 / +618** |
| **system** | 25,954 / 5,599 | 4,403 / 3,008 | 4,150 / 2,650 | CP-Y1 to Y3; TD4; edge Y1 to Y3 | Y1 none; Y2 CP-F2; Y3 GROUP, U4 | **+229 / +331** |

## 6. What this note does not claim

- Nothing was built or measured. Every target and price is an estimate read off the bodies of
  `6e0274026f` and zenoh-pico's `6a881c21dad1`.
- The cluster of a body with no owning step is this note's reading of its name; a body put in the wrong
  cluster moves bytes between ceilings, not the job's total.
- A target is a ceiling for the rewritten bodies, not a promise that the owning design's own steps reach
  it; where a design's range stops above it (U1 S1, R1, P, U6, E1), the step here replaces that range.
- The system margin is thin (section 3.4); a step that leaves an in-line take outside the receive's
  sites spends it.
- The X cluster and the heap job's allocator (closure analysis, rank 7) are not designed here.
