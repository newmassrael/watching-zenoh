# The SCE seam of the C ABI (section 5 step 7)

This note designs the C ABI side of the seam between hand-written code and the code SCE
generates from wz's documents: what the cooperative engine and the zenoh-pico preset's doors call
in generated code, which types cross, where the generated state lies, how a move of the SCE pin
lands, and the steps with the measures that judge them. It extends
`docs/c-abi-architecture.md` (P2, P3, P5, P6, P8, P10, P11 and section 5) and
`docs/zenoh-logic-as-sce-kinds.md` (section 5, the target structure); it changes neither's
decisions.

Read on the tree `b5a09705b1`, at the SCE pin `66e9b2b953`. SCE's own main was read at
`16949f61f62` (64 commits past the pin) and its branches where named, and read again at
`37b0fa4c05e`, the revision the pin moves to next (branch `sce-pin-1128`): the 30 commits
between the two are ADR 0155's (cold codecs as field tables, section 1.1), and none of the
three branches this note names (`adr0111-amend`, `adr0111-pool`, `map-lent`) is an ancestor
of `37b0fa4c05e`, nor is ADR 0154 on that main, so what this note says of them is still read off
branches.

## 1. The owning track

### 1.1 What it is

The track that moves wz's protocol logic into SCE documents is the logic-to-SCE census and what
followed it:

| part | where | what it holds |
|---|---|---|
| the census | `docs/zenoh-logic-as-sce-kinds.md`, `docs/zenoh-logic-as-sce-kinds/S1.md` to `S12.md` | 565,889 production lines classified A, K, G, S, D, X in twelve slices; the gap catalogue U1 to U18 and P; the target structure (section 5: a sans-I/O core, parsing at the boundary, concurrency in the seam only, lifecycles as events, N-version testing); the order of SCE's work; the wz-side findings W1 to W16 |
| coverage | `docs/zenoh-logic-as-sce-kinds/crates.md`, `files.md`, `scripts/lib/logic_census_coverage_gate.py` | every crate and every `src/` file of a read crate placed in a slice or excluded with a reason; a new file is red until placed |
| the C11 lane | `scripts/c11-lane.sh` (Layer Bc), `deploy/c11/footprint.tsv`, `deploy/c11/refusals.tsv` | every document under `sources/` generated as one C11 set, each unit compiled freestanding for a Cortex-M4, weighed against its recorded figure, its vectors run on the host |
| the Rust emission | `scripts/regen-codegen.sh`, `scripts/verify-codegen.sh` (Layer B), the regen-diff lane | `out/**` committed, equal to what the pinned generator writes |
| the promises | `docs/formal/` (`models.json`; `PicoApiService.tla` for the zenoh-pico API, and the mechanism models `QueryFinals`, `ResetGenerations`, `SecondLinks`, `FaceCollisions`, `E2eCounters`, `FragmentPacing`) | the level-1 promise of the API and the models of each mechanism moved, each with configurations that must fail |
| the SCE side | SCE ADRs 0084, 0108, 0110, 0111, 0146 on SCE main, and since `37b0fa4c05e` ADR 0155 (Proposed: a cold codec is a table of its fields read and written by one walker; generated only for a set that names its hot roots, which wz's `xtask` does not yet, `InlineDecode::None` at `xtask/src/main.rs` @ `let inline_decode`; its wz side is `docs/size/win-budget/codec-scale.md` steps W2 and S1); on SCE branches, still at `37b0fa4c05e`: the ADR 0111 amendment (`adr0111-amend`, `ac7a1567374`), its pool step (`adr0111-pool`, `7065d43285f`), a Rust map over storage its host lends (ADR 0154, `map-lent`, `621a42f2a34`) | the kinds and the boundary binding the moves wait for |

The rule every move keeps (owner, 2026-11-27): a mechanism moved into a document comes with its
model in `docs/formal/`, and loses neither time nor bytes, measured before and after on one
machine; a move that loses is not landed (S11 row 2 was taken back for a receive 30 to 60 percent
slower).

### 1.2 What it covers

- **What can be written in SCE, line by line**, and what each blocked line waits for (U1 to U18),
  for every crate on the cooperative path (S7 rows 1 to 68 and 107 to 108: about 12.1k lines of
  protocol logic, 8.9k of them blocked) and for the rest of wz.
- **The order of SCE's work** and the wz review of each record (ADR 0111 accepted 2026-11-22; its
  amendment reviewed by wz on 2026-11-28 in twelve points and revised on them, `ac7a1567374`).
- **Whether the C11 emission compiles and fits** a microcontroller with no C library, unit by
  unit, and whether its vectors hold (Layer Bc).
- **Which places of the C ABI rest on an `Arc` count or a `Drop` order** (S7 Summary: get
  completion, cancellation, a kept query's Final, keyexpr undeclare by its last holder, undeclare
  order by field order, a write filter's Interest, a token, a periodic job, close by handle drop,
  the open paid by `FaceOwed`, the C `drop(context)` and its release latch): each needs to be an
  explicit event in the target.

### 1.3 What it does not cover

- **The call boundary itself.** The census says what a line could become; it does not say which
  functions the cooperative engine and the doors call in generated code, which types cross, who
  owns the memory a generated machine lives in, or how a C callback is reached from a machine.
  ADR 0111 states the boundary from SCE's side (link, pool, door); nothing states wz's side of it.
  Section 4 does.
- **The C build of the preset.** Layer Bc compiles each unit alone; no lane links a C11 core
  into a library, and no statechart of `sources/` runs on a target (none has a scenario). The
  zenoh-pico preset's release library is Rust, and every generated part of it is the Rust
  emission (section 3).
- **The cost of the generated parts in the release library.** The census counts source lines;
  the size ledger counts bytes by area, and puts generated code in the area of the module that
  includes it (`out/<crate>/x.rs` to the including module; `sce_rust_runtime` to transport,
  `sce_forge_runtime` to codec, `sce_portable_bytes` to language, `deploy/size_ledger.json`).
  No report said how much of an area is generated, so a move into a document showed only as an
  area total; step S1 (section 9) adds that split to the explain report. The ledger counts text
  symbols only: a move of code into a static table (ADR 0155) leaves the area's text and lands
  in read-only data, which the cost gate's whole-file figure holds and no area does. The win
  budget's lanes read some of it by hand (`docs/size/win-budget/text.md` section 5.1:
  the transport area's 32,570 bytes include `sce_rust_runtime` 9,221 and the machine's binding in
  `session_actions` 11,449; zenoh-pico's handshake is 1,519).
- **A pin move judged by the preset's cells.** A pin move is judged today by Layers B, B2 and Bc
  and by the hosted run; none of them reads the C ABI's size by area, its instructions per message
  or its allocations after open.
- **The S class.** About 79k lines the census calls seam hold decisions (which endpoint to dial
  next, when a link is lost); splitting them into a document and a straight-line driver is named
  as a stream of the 2026-11-28 goal and not started.
- **Step 7 as written** (section 2).

## 2. Step 7 as written, and as this note takes it

`docs/c-abi-architecture.md` section 5 step 7 reads "SCE codegen totality (SCE change, reviewed by
an SCE session, then a pin move)": P6 for what SCE emits, which section 7 of that document leaves
to the generator (class **generated**). It is one condition of the seam, not the seam: the
generated modules included into the six crates are already held by their crates' totality lints
(the buffer pools, `keyexpr_match`, `reset_generations` were paid by the generator); what is not
held is the runtimes the generated code calls (`sce-rust-runtime`, `sce-forge-runtime`,
`sce-portable-bytes`), which no wz lint reaches, and the per-file panic locations section 3 of
that document names for L1. This note takes step 7 as the whole seam: protocol logic generated by
SCE, behind a thin hand-written driver and façade, with totality as its step T (section 6).

## 3. The seam today

### 3.1 What generated code the cooperative path links

| part | generated from | included in | reached by |
|---|---|---|---|
| wire codecs (views and lent writers) | `sources/codecs/*.scxml` | `out/wz-codecs/` (crate `wz-codecs`) | the session core's transport and network-message code; the pico doors read `wz_codecs::vle` and `wz_codecs::encoding_ids` (`crates/wz-capi-pico/src/codec.rs`, `encoding.rs`) |
| the session machine | `sources/session/session_fsm_unicast.scxml` (11 states, 29 transitions) | `out/wz-session-core/session_fsm_unicast_sm.rs`, module `wz_session_core::session_fsm_unicast` | `SessionEngine<R, T> = Engine<SessionFsmUnicastPolicy<SessionActionsBinding<R, T>>>` (`crates/wz-session-core/src/drive.rs`), passed to 31 functions of `drive.rs`; its 17 host actions are implemented in `crates/wz-session-core/src/session_actions.rs` (17,470 lines) |
| the link machine | `sources/session/unicast_link.scxml` (7 states, 26 transitions) | `out/wz-session-core/unicast_link_sm.rs` | `wz_session_core::link_life::UnicastLink` over `Engine<UnicastLinkPolicy<LinkBinding>>`; its 8 actions record effects in `LinkBinding`; the cooperative engine holds one per face (`crates/wz-capi-coop/src/engine.rs` @ `life: UnicastLink,`) |
| the reassembly slot machine | `sources/network/reassembly_slot.scxml` | `out/wz-session-core/reassembly_slot_sm.rs` | the reassembly of a fragmented message, with `reassembly` |
| algorithms | `sources/algorithms/*.scxml` | `out/wz-session-core/` | plain functions: key expressions (`keyexpr_match.rs`), `key_facts`, the capacity rules (`capacity.rs`), fragment pacing, the wrapping ticks, `stream_deadline`, `declaration_stall_deadline`, `take_generation` |
| buffer pools | `sources/network/*_pool_*` | `out/wz-session-core/session_slot_pool_mcu.rs`, `out/wz-runtime-coop/reassembly_pool_mcu.rs` | the session slots and the reassembly buffers |
| SCE runtimes | `vendor/sce/backends/rust/` | `sce-rust-runtime` (the machine's `Engine`), `sce-forge-runtime` (the codec runtime, `Bounded`, `proven`), `sce-portable-bytes` (map storage) | every part above |

The three machines a unicast client session runs (session, link, reassembly slot) are held to the
reactive class one event turn serves (`crates/wz-session-core/src/machine_class_tests.rs`).

### 3.2 What is wrong with that shape

| what | why it is not the target | principle |
|---|---|---|
| A machine's action is `fn(&mut self)` with no argument and no result. What it sends, with what data, is read by the binding from host state: `send_init_syn`, `send_open_syn`, `release_link`, `start_lease_monitor` are bodies of `session_actions.rs`, not of the document | the decision of what goes on the wire and the data it carries are in the binding; the document holds only the order of the steps (the census's note on S1's A rows: the statecharts' behaviour is carried by host actions) | P8; census section 5 item 2 |
| The host chooses which event a link receives: `link_life.rs` walks the endpoint rows, reads the deadline and picks `DialNext`, `DialExhausted`, `HandshakeHeld` or `LinkLost` before the machine sees anything | a decision in the seam (the S class) | P2 |
| The link machine has no datamodel and no `cond`: the walk's numbers (`LinkData`: the endpoint row, the dial's stage, the deadline, the end of a wait, whether the link has been up, the role) are the host's, and the machine is reached as `Engine<P>`, a generic Rust type | the document states the order of the steps and not the walk; no C11 core can stand behind a generic Rust type | P5, P8 |
| Every send builds its frame in hand-written code (`open_frame_lent`, `lend_frame`, `drain_conduits`) and lends from a hand-written book (`crates/wz-runtime-coop/src/link_storage.rs` @ `pub trait TxStore {`, the census's W4) | the batch's sequence numbers and congestion policy are protocol logic outside the documents | ADR 0111 D3, D4 |
| Completion, undeclare, cancel and close rest on an `Arc` count or a `Drop` order in the doors and the engine (section 1.2) | a lifetime that is not an event cannot be a machine's | census section 5 item 4; P11 |
| The engine's runtime is compiled once per machine: `EngineHost`'s methods in three bodies each, 1,454 bytes of second and third copies (`docs/size/win-budget/text.md` X3) | a cost of the shape, not of the logic | P9 |

## 4. The target form of the seam

### 4.1 Where it lies

The generated core is L1 (codecs, already), L2 (establishment, lease, sequence numbers, batching,
reassembly) and L3 (the session's tables and their rules). The hand-written side of the seam is
L0, the driver (wait set, timers, the read task, sockets, the lent memory), and L4, the façade (the
C types, the C callbacks). The seam is the set of calls between them and nothing else: a fact the
core holds is never also held by L0 or L4 (P1), and L0 and L4 make no protocol decision (P2, P7).

The seam's shape is SCE ADR 0111's, read from the driver's side:

```
  C program
     | z_* / zp_*                                  L4 facade: C types, the callback triples
     v      ask(input) -> completion + outputs
  +----------------------------------------------------+
  | generated core: session machine, link machines,    |   one region, one drive
  | reassembly, entity tables, codecs                  |
  +----------------------------------------------------+
     ^ pump_into(link, rx slot)    | armed tx slots, invokes, wake-at, link-close
     |                             v
  L0 driver: wait set, timers, sockets, pools over the region
```

### 4.2 Calls into the core

| call | from | what it carries | ADR 0111 |
|---|---|---|---|
| `ask(input)` and `post(input)` | L4: `z_open`, `z_put`, `z_declare_*`, `z_undeclare_*`, `z_get`, `z_close`, `zp_read`, `zp_spin_once` | a typed input; an ask borrows the caller's data (a key, a payload) until its completion | D5 |
| `pump_into(link)` | L0, when a link is readable | the link instance; the framer and the row codecs read the slot, the machine receives typed messages one macrostep each | D2 |
| `advance_time(now)` | L0, when the earliest deadline the core named has passed | the host's clock; no machine reads a clock of its own | census 4.2 (`<machine>_init_with_clock`, `advance_time_ms`) |
| `tx_complete(slot)` | L0, when a link's driver has sent a slot | the slot's `SlotIndex` | D3, D4 |
| `invoked(result)` | L0, when a dial or an accept it was asked for has an answer | the link handle, or a typed failure (retryable or not, and why) | amendment (wz review items 1 to 3) |
| `ended(handle)` | L4, when the C program ends an object (`z_drop`, `z_undeclare_*`, `z_close`) | the handle | amendment (explicit host ends) |

### 4.3 Calls out of the core

| call | to | what it carries |
|---|---|---|
| armed slots, in priority then arming order | L0's link driver | the slot index; the driver writes its prefix in the headroom and hands prefix and batch as one range |
| `invoke`: a dial, a listen, a socket | L0 | one locator and its deadline (one invoke, one locator; the order, the retry and the backoff are the document's) |
| `link-close(link)`, after the armed slots or discarding them | L0 | the instance; a discarding close returns its armed slots unsent |
| `wake_at(t)` | L0 | the earliest deadline the core holds, read after each macrostep |
| outputs of a macrostep | the drive holder, or the asker | a delivery: the entity handle the callback is kept under, and views of the sample over the rx slot; a reply; a completion |

### 4.4 Types that cross

- **Handles.** Every name that crosses is a generational index: a `SlotIndex` (slot and generation,
  `u32` each) for a pool slot, a link handle for a link instance, an entity handle for a
  publisher, subscriber, queryable, token, query or matching listener. In Rust each is a
  `#[repr(C)]` value whose index part is `NonZero` (P10), so `Option<Handle>` is the handle's
  size; in C11 a plain struct of the same layout. A stale handle is refused where it is used,
  counted, and changes nothing.
- **Views, not copies.** A received sample crosses as views over its rx slot (the record view of
  its codec, ADR 0102 section 1.1); the slot's hold count includes every output that borrows it,
  and L4 releases it when the callback returns (D4's slot lent to its outputs). An asked input
  crosses as a borrow of the caller's bytes. Nothing crosses as an owned message (P4).
- **Outcomes, not sentinels.** A transmit operation answers `tx_outcome` (`ok`, `slot-full`,
  `pool-exhausted`, `past-limit`, ...); a refused frame is the `refusal` record (path, reason,
  offset, header, dropped); an ask answers `processed`, `unseen`, `refused`, `timed-out`, `depth`
  or `inside-macrostep`. L4 maps each to its preset's codes in one table (P10).
- **No callback crosses.** The core names an entity by its handle; L4 keeps the C triple
  `(call, context, drop)` in a table of its own under the same handle (the census's reading of
  U1: "callbacks, sinks, handles and sockets stay in a host table under the same key"). A function
  pointer is not data a document can hold, and keeping it out is what lets one document serve the
  zenoh-pico and zenoh-c presets.

### 4.5 Memory

The core's state is the session region's (P3). Every generated machine, map and pool is
constructed in place in a span the region lends (`init_in` of a `MaybeUninit` slot, as
`link_life::UnicastLink` is today), its size and alignment build constants that the region's plan
sums (step 6a's `SessionRows` and `TransportRows`). A pool is `Pool::over(span, count, length)`
with the count and length the session negotiated (D4); a map is a bounded map over lent storage
(ADR 0154), so no table hashes where a linear look is cheaper and none allocates. An empty
machine, map and pool is all zero bytes. The bounds come from `wz_config.py` as every capacity
does, and an exhausted table answers a refusal at the ask that needed it.

### 4.6 Callbacks and lifetimes

- **Who runs a callback.** The outputs of a macrostep are handed out by the drive's holder after
  the step, and an asker's outputs to the asker on its thread (D5): no lock is held across a
  callback (section 8 of the architecture), a put made inside a subscriber's callback has
  completed its delivery to this process before the put returns (wz's measurement R3069), and a
  program may hold its own lock across `z_put` that its callback takes.
- **Undeclare waits for the last call.** `ended(handle)` is posted; the core stops handing out
  outputs for the handle at once. L4's undeclare returns after the last running call of the
  callback has returned and its `drop` has run (P11), using the row's call latch; this wait is
  L4's, not the core's (wz review item 10).
- **Close is an ask answered later.** `z_close` is an ask whose reply the session machine sends
  after it has armed the Close, closed its links, seen their `closed` events and seen every
  callback finish. It ends every handle of the session; an entity with no handle (a background
  subscriber) ends with it.
- **Nothing ends by `Drop`.** Every count and drop order of section 1.2 becomes one of these
  events. Where an API's contract makes `Drop` the end (zenoh's Rust API), the adapter's `Drop`
  calls `ended`, which is an explicit end.

### 4.7 One description, two bindings

The seam is stated once, as the documents' interfaces: link rows, event schemas, the ask inputs
and outputs. SCE emits it for Rust and for C11. The release library is one language: the Rust
façade calls the Rust emission directly, inlined under fat LTO (P5), and no call crosses
`extern "C"` inside the library. The C11 emission of the same documents is judged against it by
running the same scenario traces through both (census section 5 item 5): first as a lane beside the
library (Layer Bc gains machine scenarios and runs them on the host and under QEMU), then, if the
owner asks for an image with no Rust toolchain, as a C build of its own over a C driver and C
doors that call the same seam.

### 4.8 Rejected

- **A Rust façade over a C11 core through `extern "C"`.** Every seam call becomes an opaque call
  the optimiser cannot inline, and the region's layout is stated twice. One language per build
  keeps P5.
- **A seam of host actions with no data (today's).** It keeps the logic in the binding.
- **The driver deciding the dial order or the retry.** zenoh and zenoh-pico retry differently (one
  stays on a locator, the other cycles and drops what cannot be retried); a preset's policy is a
  document's, chosen per preset.
- **Callbacks held by the core.** A function pointer in a document's datamodel ties the document to
  one ABI and cannot be compared or copied as data.

## 5. How a pin move lands

A pin move is one SCE landing at a time (`python3 scripts/lib/sce_autoroll.py plan --sce <clone>`
names it, SCE ADR 0078 section 4), on its own branch, in one commit with what it regenerates:

1. **Pointer and generator.** `vendor/sce` moved and staged (a build through the cargo shim builds
   the committed pointer), the generator built at that revision (`scripts/build-sce.sh`; a hand
   run names `sce-codegen --version`).
2. **Regeneration.** `scripts/regen-codegen.sh` rewrites `out/**`; the same commit adapts every
   wz caller of a generated type the landing changed, following the landing's section of SCE's
   `docs/SCE_CODEC_CONSUMER_MIGRATION.md`. A commit with the pointer and without its `out/**` is
   refused by the regen-diff lane.
3. **Generator lanes.** Layer B (every document emits, every refusal in its declared words),
   Layer Bc (every C11 unit compiles freestanding; `deploy/c11/footprint.tsv` and
   `refusals.tsv` move only with the reason in the commit).
4. **The seam's cells, before and after on one machine.** The size ledger by area on its four
   cases (`pico-client-coop-nostd`, `pico-client-coop-nostd-on-use`, `pico-peer-coop`,
   `pico-api-coop-nostd`; and the Windows DLL when the landing changes a runtime), with step
   S1's split by who wrote each byte, and the whole file the cost gate measures where the landing
   moves code into data (ADR 0155's tables); the capability cost cases; allocations after open
   (0); the stack bound; and the instructions per message of each stage the landing reaches
   (`docs/size/win-budget/ir-receive.md`, `ir-send-query.md`). A cell that loses stops the move: it
   goes back to the SCE session with the measurement, and the pin stays.
5. **Promises.** The models of `docs/formal/models.json` the moved code implements are run (SANY
   and TLC) and every must-fail configuration still fails.
6. **The build entry.** Today the codec leg of the regeneration links `sce_build` in process;
   ADR 0111 D6 makes the `sce-codegen` command line the only interface another repository uses.
   When D6 lands, the regeneration moves onto it (`--plan`, `--write-deps`, `--check`) in its own
   pin move, and `out/**` must come out byte for byte the same.

## 6. Steps and their measures

Each step lands on its own and keeps every test green; "loses" in the last column stops the
landing (section 1.1's rule).

| step | SCE needs | what moves | measured by | done when |
|---|---|---|---|---|
| S0 | nothing | this note: the seam's register (section 3) and its target (section 4) | none | landed |
| S1 | nothing | the size ledger's explain report splits each area's wz bytes by who wrote their source (generated: a file under `out/`; SCE runtime: a file under `vendor/sce/`; hand-written: any other file; no source line), per area and for the library; the baseline recorded for the ledger's four cases | the report itself; the area totals do not move | the baseline is in `docs/size/win-budget/size.md` beside the area readings |
| S2 | nothing (a `sce-static` datamodel; section 8 says what is to be proven first) | the decisions the binding makes with kinds SCE has, first the link's walk: the endpoint row, the dial's stage, the timeouts and the choice among the classified events move from `link_life.rs` into `unicast_link.scxml`; the host gives the input, the machine decides (section 8) | sessions area (`link_life` and the generated `unicast_link` are both `wz_session_core`'s; S1's split: generated up, hand-written down by more); the open and close row of `ir-send-query.md`; the `link_life` and `dial_in_flight` tests; a model of the walk in `docs/formal/` | `link_life.rs` raises one event per input, holds no number of the walk, and reads of the machine its state and its published row |
| T | runtime totality in SCE | P6 for `sce-rust-runtime`, `sce-forge-runtime`, `sce-portable-bytes` on the release path: no panic reachable from input, measured as the panic sites the release library links from them; the codec's per-file panic locations (architecture section 3, L1) | the size gate's forbidden symbols; the language area | no panic path from an SCE runtime in `pico-client-coop-nostd` |
| S3 | ADR 0111 steps 2 and 3 (lent pool, transmit side) | the transmit book (`link_storage.rs`, W4) becomes the generated pool over the region (`Pool::over`, headroom, `SlotIndex`); the session machine opens, appends and arms batches with their outcomes; the driver takes armed slots | Ir per put (`ir-send-query.md`); transport area; batches per burst (the batching cells); allocations after open 0 | no hand-written batch or lend book on the send path |
| S4 | ADR 0111 steps 4 and 5 (a machine imports a link; the receive coupling), and the generated decode of one pass (`ir-receive.md` section 7) | the in-place receive becomes `pump_into`: a batch split into typed messages, the rx slot lent to events and outputs, the refusal record; the decode-error decisions (close, drop, ignore) move into the session machine | Ir per received message by stage (`ir-receive.md`; record decode at most 350); transport and codec areas | `rx-in-place`'s hand-written walk is gone |
| S5 | ADR 0111 amendment (asked link open, explicit host ends) and step 7 (drive and ask) | the dial plan into the document (one invoke, one locator); the engine's session lock, its read task's turn and its deferred callbacks become the drive; doors become asks; `z_close` an ask answered later; every `Drop` end of section 1.2 an `ended` input | p99 cells (`docs/c-abi-migration/win-p99.md`); Ir per put from a callback (R3069 order test); the stack bound under `SCE_MAX_ASK_DEPTH`; `PicoApiService.tla` refinement; the proof of ADR 0084's inbox that SCE's formal work runs | no `Arc` count or `Drop` order decides a protocol end |
| S6 | ADR 0154 (lent map storage, map slot) and the one-lookup lowering; ADR 0146 (U17); item 4c (U7) | the entity tables of step 4 (subscribers, then queryables, tokens, queries and replies) move into the session machine's maps over the region; L4 keeps only the callback triples under the same handles | sessions area against zenoh-pico's 27,666; Ir of the subscriber look-up stage; allocations 0; each table's model | the session core holds no hand-written entity table |
| S7 | Layer Bc machine scenarios; C11 runtime of the drive and ask | N-version: the scenario traces of the cooperative engine's machines run on the Rust and C11 emissions and compare equal, on the host and under QEMU | trace equality; the C11 footprint per unit | every machine of the client session has a scenario that both emissions pass |

S2 to S6 follow the architecture's own steps where they meet: S3 and S4 are what step 6c and the
receive of step 6 take over once ADR 0111's parts exist, and S6 moves the rows step 4 has already
made one set. A step that lands before its architecture step has nothing to move.

## 7. Open points

- **The first step that changes code (S2) needs no SCE change but needs the generator and a
  measurement host:** a document edit is landed with its regenerated `out/**` and the S1 split
  around it. Section 8 designs it; whether a `sce-static` machine builds into the no-allocator
  image is its first measure (section 8.7).
- **A C build of the preset.** Whether the zenoh-pico preset is to ship also as an image built from
  the C11 emission with a C driver (no Rust toolchain) is the owner's choice; this note's seam
  allows it (section 4.7) and does not require it.
- **Which machine holds a session's tables** (one session machine with the entity maps, or a
  machine per entity kind under it) is decided when S6 starts, by U7's form (item 4c) and by the
  measurement of each.
- **The names of the calls in section 4.2** (`ask`, `invoked`, `ended`, ...) are this note's; the
  generated names are the ones SCE's records give when they land, and wz takes those.

## 8. Step S2 in detail: the link's walk into `unicast_link.scxml`

### 8.1 What is there now

`sources/session/unicast_link.scxml`: seven states, 26 transitions, 20 events, eight no-argument
duties, no datamodel and no `cond` (its header: "Classification is the host's"). The walk is
`crates/wz-session-core/src/link_life.rs`: `LinkData` holds the endpoint count, the row
dialled, the dial's stage (`DialStage`: owed, pending, made), the deadline of a dial and of its
handshake, the end of a wait, whether the link has been up, the role and the four times;
`UnicastLink::input` reads them and raises one of the 20 classified events (`dialing`, `walk`,
`walk_on`, `lost`, `walk_from_idle`, the tables `FROM_DIALING` and `FROM_HANDSHAKING`), and
`Effects` takes the row, the row the input found the link at, a given-up flag and a gone flag
from the host's numbers, not from the machine. The census files this as S1 row 80, class G.

### 8.2 What the document holds after it

The document becomes `datamodel="sce-static"` (SCE_ACCEPTED_SUBSET.md section 2.15: typed
variables are native fields of the generated machine, every expression a forge expression, no
script engine). Its variables:

| variable | type | initial | written by |
|---|---|---|---|
| `endpoints` | `uint32` | 0 | `link.configure` |
| `taken` | `bool` | false | `link.configure` (the role) |
| `redials` | `bool` | false | `link.configure` (`redial_ms` given) |
| `open_timeout_ms`, `redial_ms`, `accept_timeout_ms` | `uint64` | 0 | `link.configure` |
| `has_been_up` | `bool` | false | `link.established` |
| `row` | `uint32`, published (`sce:direction="out"`) | 0 | the walk |

The dial's stage is no variable: `Dialing` becomes a compound state of three, `Owed` (its
initial child), `Pending` and `Made`, so a stage is where the machine is. The times enter the
document because which one applies where (a dial answered at once counts its handshake from the
answer, a wait to dial again from the input that ended the dials, an accepted link its own
timeout) is the walk's rule; the host keeps only `dial_look_ms`, how often it looks at a dial
under way, which is the driver's cadence and no rule of the walk.

The deadlines are not held as instants: the machine asks for one timer per link by duty
(`arm_timer(ms)`, `disarm_timer`), the owner keeps its due time in its wait set (section 4.3,
`wake_at`), and a look at or past it raises `timer.due`. No machine reads a clock (section 4.2),
and no event carries the time, so the only payload is the configuration's.

### 8.3 Events

The host raises one event per `LinkInput`; the 20 classified events go.

| event | payload (event schema) | raised for |
|---|---|---|
| `link.configure` | `link_configure_schema.scxml` (new, `sources/session/`): `endpoints` `uint32`, `taken` `bool`, `redials` `bool`, the three times `uint64` | once, by `init_in` after `initialize` |
| `link.open` | none | `Open` |
| `link.taken` | none | `Taken` |
| `dial.pending`, `dial.made`, `dial.refused` | none | `DialPending`, `DialMade`, `DialRefused` |
| `handshake.begun` | none | `HandshakeBegun` |
| `handshake.refused.endpoint`, `.task`, `.fatal` | none | `HandshakeRefused(Endpoint, Task, Fatal)`: three names, so no enum document and no schema |
| `link.established`, `link.ended` | none | `Established`, `Ended` |
| `node.held`, `node.free`, `node.unreached` | none | `HeldElsewhere`, `NodeFree`, `NodeUnreached` |
| `timer.due` | none | a `Tick` at or past the armed timer; a `Tick` before it raises nothing |
| `link.close` | none | `Close` |

`link.ended` changes its meaning (today: the established link ended and none is dialled again);
the other removed names are `dial.next`, `dial.exhausted`, `dial.ended`, `dial.gone`,
`handshake.done`, `handshake.next`, `handshake.exhausted`, `handshake.ended`,
`handshake.gone`, `handshake.held`, `held.over`, `link.lost`, `link.gone`, `backoff.over`.

### 8.4 Duties

| duty | argument | where | replaces in `link_life.rs` |
|---|---|---|---|
| `dial_endpoint` | `row` | `Dialing` on entry | `Effects::dial`'s row from `LinkData` |
| `begin_handshake` | | `Owed` and `Pending` on `dial.made` | unchanged |
| `give_up_dial` | `row` | `Pending` on `timer.due` | the `gave_up_dial` flag and `from` |
| `end_handshake` | `row` | every way out of `Handshaking` but `link.established` and `link.close` | `from`, read before the input |
| `bring_up` | | `Up` on entry | unchanged |
| `lose_link` | | every way out of `Up` but `link.close` | unchanged |
| `arm_timer` | `ms` | `Owed` on `dial.pending` and `dial.made` (`open_timeout_ms`), `Idle` on `link.taken` (`accept_timeout_ms`), `Backoff` on entry (`redial_ms`) | `deadline_from`, `until_us` |
| `disarm_timer` | | `Up` and `Held` on entry | the `None` of `wake_at` in those states |
| `face_gone` | | a taken face's way to `Closed` | `Effects::gone`, matched on three event names |
| `end_session` | | the walk's end, a fatal refusal, an open with no endpoint | unchanged |
| `let_go` | | `link.close` from `Dialing`, `Handshaking`, `Up` | unchanged |

Eleven duties: `DutyOutbox` and `Duties` (`crates/wz-session-core/src/duty_outbox.rs`, a `u8`
set shared by nine other hosts) widen to `u16` for every host; their constants change type, not
value. The arguments are kept in `LinkBinding` beside the set: `dial_endpoint`'s row apart from
the row `give_up_dial` and `end_handshake` name, since one macrostep can end the handshake of
one row and dial the next (the transition's content runs before the target's entry, W3C SCXML
3.13).

### 8.5 The walk

Written once, as an `<sce:template>` (SCE_ACCEPTED_SUBSET.md section 2.9) used at each place it
runs, with the event, the source state and the duties of the way out as its parameters. On an
event that ends the dial or the handshake of `row`, the first of these rows whose `cond` holds:

| | cond | target | content |
|---|---|---|---|
| 1 | `taken` | `Closed` | the way out's duties, `face_gone` |
| 2 | `saturatingAdd(row, 1) < endpoints` | `Dialing` | the way out's duties, `row = saturatingAdd(row, 1)` |
| 3 | `redials && has_been_up` | `Backoff` | the way out's duties |
| 4 | none | `Closed` | the way out's duties, `end_session` |

Where it runs: `dial.refused` in `Owed` and `Pending`; `timer.due` in `Pending` (way out:
`give_up_dial(row)`); `handshake.refused.endpoint` in `Made`; `link.ended` and `timer.due`
in `Handshaking` (way out: `end_handshake(row)`). `handshake.refused.task` in `Made` takes rows
1, 3 and 4 (no endpoint is dialled further), `handshake.refused.fatal` row 4 alone.

The other transitions: `Idle` on `link.open` to `Closed` with `end_session` where
`endpoints === 0`, else to `Dialing` with `row = 0`; `Idle` on `link.taken` to `Handshaking`
with `row = 0` and `arm_timer(accept_timeout_ms)`; `Owed` on `dial.pending` to `Pending` with
`arm_timer(open_timeout_ms)`; `Owed` on `dial.made` to `Made` with `arm_timer` and
`begin_handshake`, `Pending` on `dial.made` to `Made` with `begin_handshake` (the dial keeps
the timer it was given); `Made` on `handshake.begun` to `Handshaking`; `Handshaking` on
`link.established` to `Up` with `has_been_up = true`; `Handshaking` on `node.held` to
`Closed` with `end_handshake(row)` and `face_gone` where `taken`, else to `Held` with
`end_handshake(row)`; `Up` on `link.ended` to `Closed` with `lose_link` and `face_gone` where
`taken`, to `Dialing` with `lose_link` and `row = 0` where `redials && endpoints > 0`, else to
`Closed` with `lose_link` and `end_session`; `Held` on `node.free` and `Backoff` on
`timer.due` to `Dialing` with `row = 0`; `link.close` from every state but `Closed` as today.

The document stays in the reactive class `machine_class_tests.rs` holds: a compound state, guards
on rows, no eventless transition, no `<history>`, no `<parallel>`, one target each.

### 8.6 What stays in `link_life.rs`

`UnicastLink` keeps its API (`init_in`, `new`, `role`, `endpoint_row`, `phase`, `wake_at`,
`read_link`, `input`, `Effects`, `LinkIo`, `carry`), so `wz-capi-coop` does not change.
`input` maps a `LinkInput` to its event by one table, and a `Tick` to `timer.due` when the
timer is due; it holds `dial_look_ms` and the timer's due time (set by `arm_timer` at the
input's time, cleared by `disarm_timer` and when it fires). `phase` reads the machine's state
and its published `row`, with the timer for `Handshaking`'s deadline and `Backoff`'s end;
`wake_at` is now for `Owed` and `Made`, the sooner of the next look and the timer for
`Pending`, the timer for `Handshaking` and `Backoff`, none elsewhere; `read_link` reads a
handshake over at its link's end or its timer, and an up link's look is its state and its end as
today, so the receive path does not change.

### 8.7 What is to be proven first, and the fallback

No document of `sources/` is `sce-static` today. SCE's Rust template emits a static datamodel
under `no_std` (`tools/codegen/templates/rust/state_machine.rs.jinja2` at `37b0fa4c05e`,
the `static_datamodel` and `no_std` branches), but no build of wz has compiled one, with
`<sce:arg>` on a duty, into the no-allocator image. So the step's first commit is the document
and its regeneration alone, built by the main session as the `pico-client-coop-nostd` case
builds; a refusal of the generator or a build that needs an allocator stops the step here, and
this note records which. The fallback keeps the numbers in the host and moves only the choice:
each walk event carries its facts as a typed payload (`next_left`, `redials`, `taken`),
read by `cond`s, the shape `scouting.scxml` already uses for `hello.received`; it is a lesser
step, since the host still holds the walk's numbers.

### 8.8 The regeneration the main session runs

1. The commit edits `sources/session/unicast_link.scxml`, adds
   `sources/session/link_configure_schema.scxml` and the walk's template beside it. The
   schema is emitted into the machine's own file by `emit_statechart`, as
   `hello_received_schema` is into `scouting_sm.rs`; the `xtask` list does not change.
2. `bash scripts/regen-codegen.sh --stage1`, then `--stage2`:
   `out/wz-session-core/unicast_link_sm.rs` is the only generated file that moves.
3. Layer B (`scripts/verify-codegen.sh`) and the regen-diff lane.
4. Layer Bc (`scripts/c11-lane.sh`): the `unicast_link_sm` row of `deploy/c11/footprint.tsv`
   (`5324 1137 0 4` today) moves, committed with the reason.

### 8.9 The cells, before and after on one machine

| cell | where | holds when |
|---|---|---|
| the sessions area, with S1's split | `size_ledger_gate.py --explain` on the four cases | generated up by less than hand-written goes down; no other area moves |
| the whole file | the cost gate's ceiling rows of the four cases | no case grows |
| the link per face | `size_of::<UnicastLink>()` (the region's face rows) | not larger: the engine gains the variables, `LinkData` loses the walk |
| open and close | `docs/size/win-budget/ir-send-query.md` (142,794.9 instructions today) | not more |
| the receive window | `docs/size/win-budget/ir-receive.md` | unchanged (`read_link` of an up link is as before) |
| allocations after open | `docs/size/win-budget/heap.md` | 0 |
| the stack bound | the stack bound gate | not deeper |
| behaviour | `link_life`'s 26 tests by their names and assertions; `wz-capi-coop`'s `dial_in_flight`, `redial_heap` and `faces` tests; `machine_class_tests::the_link_machine_is_of_the_reactive_class` | all pass unchanged |
| the promise | `docs/formal/LinkWalk.tla` and `LinkWalk.cfg` in `models.json`, with must-fail configurations: a taken face that walks on (`LinkWalk_without_taken_rule.cfg`), a session that backs off before it was ever up (`LinkWalk_without_first_up.cfg`), a task refusal that dials the next endpoint (`LinkWalk_without_task_stop.cfg`) | each must-fail configuration fails |
| the census | `docs/zenoh-logic-as-sce-kinds/S1.md` row 80 | reclassified in the same landing |

Which way the sessions area goes is not estimated here: the host loses the walk and its
classification, the generated machine gains its guards, assignments and a typed payload. The
ledger decides, by the rule of section 1.1.

## 9. Record of landed steps

| step | commit | what it did | what holds it |
|---|---|---|---|
| S0 | `bae9be3a81` | this note: the register of the seam (section 3), its target (section 4), the steps (section 6) | none (a design) |
| S1 | `5b2d0e59a7` | `scripts/lib/size_ledger_gate.py --explain`: every wz source file is read in the checkout by its path (`RustSources.checkout_file`) and named generated (under `out/`), SCE runtime (under `vendor/sce/`) or hand-written (`source_origin`); each area's wz side and the whole library say their bytes by origin, bytes of no source file apart (`origin_bytes`), printed against the previous report (`previous_origins`); each wz source file's row says its origin; report schema 6. Nothing is graded by it and no area moves | four selftest arms: the checkout path of a file and of one outside it; the origin of a file by its path's segments (`out/`, `vendor/sce/`, `output/`, `vendor/scel/`, the cargo home, the standard library); the split of each area and of the library adding up to the bytes; the printed split against a previous report, a part given as no number and a report with no split. The baseline (the split of the four cases) is the main session's `--explain` run, recorded in `docs/size/win-budget/size.md` |

## 10. The open's request: the link machine's turn printed as code

Asked by step O4 of `query-heap.md` section 6.5, for the SCE session to review; nothing here is
measured by this note, and nothing changes in wz until SCE lands a form and a pin move brings it
(section 5).

**What the open spends interpreting.** W's open read by function (`query-heap.md` section 6.4,
`host-20261128T034036` on `916c720d8f`, exclusive, an open): the link's life run by the SCE engine
is 9,772 of 58,134, the second stage after the region's plan. Its largest bodies are the row walk's
and the turn's: `enter_states_from_rows` 1,347, `Turn::run` 1,173, `select_transition_from_rows`
1,053, `Turn::take_event` 997, `exit_active` 718, `EngineHost`'s store 605 and queue 465,
`exit_states_from_rows` 458, `UnicastLink::input` 441, `entry_path` 422. The handshake is a linear
path (dial, InitSyn out, InitAck in, OpenSyn out, OpenAck in, up), one input at a time, each walked
through the document's tables: the selection from candidate rows, the exit and entry sets read off
rows, the event queued and taken again. Main's open run on int-1128m (`host-20261128T094002`,
`query-heap.md` section 6.7) reads the same bodies at 8,161 of W's 58,448 an open (P 50,004).

**What is asked.** The form `docs/sce-proposals/compiled-reactive-turn.md` proposes for a machine
of the reactive class (SCE ADR 0148): its turn printed as its own transition body, a `match` over
the state and the event whose arms run the transition's content and store the next state, no tables
and no interpreter, the generator choosing it per document where it is the smaller form (that
note's section 6), with an exhaustive differential test against the table form. That proposal is
argued by size (its cell M9 of `docs/size/win-budget/text.md`); this request adds the instruction count
of the open as its second measure, which ADR 0135's measurement of the retired step function
(ADR 0129) did not read: an open's interpreted rows above are what such a body removes, about
4,000 to 6,000 an open by this lane's estimate (the walk's, the selection's and the queue's bodies
less the arms' own work), and the link machine's other turns (a close, a lease's end) with them.

**Measured by, and done when.** `scripts/pico-compare.sh opprofile open`: the open's
`*_from_rows`, `Turn::run` and `Turn::take_event` rows gone from the link machine's path and the
open at about W 53,000 or under; the size ledger's sessions area not above its reading before (the
proposal's own bound); the `link_life` and `dial_in_flight` tests and S2's model of the walk
unchanged. Done when the link machine's turn in the shipped preset runs no row walk.

**How it meets S2.** S2 moves the link's walk into `unicast_link.scxml`, which makes the document
the machine more of the open; printed as code, that move costs the open no interpretation, so the two
are one direction and either may land first. Neither needs the other's pin.
