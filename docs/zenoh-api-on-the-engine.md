# The zenoh Rust API over wz's engine (the seam of the top crate)

Status: in progress, 2026-12-13.

What is measured, what is decided, what was a hypothesis to try before deciding it, and what is
open, for the seam between the surface of upstream's `zenoh` crate and wz's engine. The build
configuration's decision C13a (the `zenoh` crate stands on wz's engine and is not a second
implementation of upstream) requires this seam to be written and reviewed before any path of the
top crate is: no file of `crates/wz-zenoh` carried an item until the acceptance test of section 5
had been run. Decisions follow the standing criterion of this tree (the long-term correct design,
cost not counted); the reason for each is next to it.

## 1. The question

The fourteen lower crates of the family (`zenoh-result` to `zenoh-sync`) are landed, each equal to
upstream's by its surface and by differential tests. The top one, `zenoh`, is behaviour: a
session that opens, scouts, publishes, subscribes, queries, answers and watches liveliness. C13a
says it is an upstream-shaped surface over wz's own session engine and never a second
implementation of upstream's session beside it. This note answers where exactly the surface ends
and the engine begins, what each side owns, which engine, and in what order the paths are written.

## 2. What upstream's `zenoh` is made of (measured on the pinned source, 2026-10-25)

- **`api/`, 19,466 lines.** The public API: `session.rs` (3,763 lines), the builders, `publisher`,
  `subscriber`, `queryable`, `querier`, `query`, `liveliness`, `matching`, `scouting`, `info`,
  `connectivity`, and the data types (`bytes`, `encoding`, `key_expr`, `selector`, `sample`,
  `handlers`, `config`, `timestamp_stack`, `cancellation`).
- **`net/`, 26,044 lines.** Upstream's engine: the runtime and its orchestrator, the routing tables
  and four hats (client, peer, router, broker), the interceptors, the admin space, the namespace
  decorator (a module of `net/`'s routing) and the protocol planes.
- **The join is not a handful of names; it is a seam upstream already cut.** `api/` is generic over
  a runtime: `Session` holds a `GenericRuntime` built from a
  `RuntimeBuilder`, and `api/` names `IRuntime` (about 18 methods: scouting, matching status by
  destination, the timestamp-stack instant, transports and links, the face id, the HLC) behind
  `DynamicRuntime` / `WeakDynamicRuntime` (the trait and its wrappers sit in the runtime module of
  `net/`). Below that,
  `Primitives` (7 methods) and `EPrimitives` (6) carry the network messages
  (the primitives module of `net/`). `Session` is both the owner of the API's state (its
  subscriptions, queryables, pending queries, declared resources, callback groups) and the
  `EPrimitives` of its own face. `api/` also uses `zenoh-transport`, `zenoh-link` and `zenoh-task`
  inside its code (`connectivity.rs`, `info.rs`, `session.rs`, `scouting.rs`, `admin.rs`); none of
  their types is in a signature.
- **The public surface names landed crates, and a few third-party ones the family already
  depends on.** The three committed arms name `zenoh_protocol`, `zenoh_keyexpr`, `zenoh_config`,
  `zenoh_core`, `zenoh_util`, `zenoh_result`, `zenoh_buffers`, `zenoh_macros` (the unstable arms
  only), `zenoh_shm` (the shared-memory arm) and `uhlc`, `serde_core`, `futures_core`. No further
  family crate is owed (the plugin and `internal` surfaces are outside the arms, which
  carry the public API the family replaces).
- **The behaviour gate exists upstream, and half of it needs a router.** `zenoh/tests` holds 31
  integration test files and `examples` 31 programs; `zenoh-ext` is the ecosystem crate. 24 of the
  31 tests carry a `cfg` on `unstable`, `internal`, `shared-memory` or plugins, and 15 open
  sessions in router mode. A separate `regions` target needs `internal`, which the arms leave out.

## 3. What wz has

- **An engine with a Rust API of its own.** `wz-runtime-tokio` carries `Session<R, T, Tp>` with
  publisher, subscriber, queryable, querier, liveliness, matching listeners, held queries and an
  admin space (`crates/wz-runtime-tokio/src/session/`, 31,576 lines with its tests). One such
  session is one unicast peer. It has its own six-runtime pool (`runtime_pool.rs`).
- **A face registry above it, which only pico's ABI reaches through the port.** `wz-capi-core`
  holds the model a C session needs and a Rust session needs too: one session and N peers, a
  declaration store replayed onto each face as it comes up, one thread and one runtime per session
  (`drive.rs`: `new_current_thread` or `new_multi_thread` per session), the race-free close and the
  drop-outside-the-lock discipline. It opens through `drive::open_blocking`.
- **A port with two clients, one of which is not the zenoh-c ABI.** `wz-capi-port` is the
  vocabulary an ABI and an engine both name (ids, callback factories minted once per face, the held
  query, `SessionEngine` of about 35 methods, `SessionDrive`, the cancellation module). Only
  `wz-capi-pico` goes through it. The zenoh-c ABI does not: `wz-capi-c` has no dependency on
  `wz-capi-port`, and `wz-capi-c` names `wz-runtime-tokio` 245 times (`docs/capi-pico-on-coop-engine.md`
  D4 keeps it on that engine). The port states what it lacks: scouting and the advanced publisher
  (`engine.rs`:15-19), and `SessionDrive::as_any` is the downcast by which an ABI reaches what the
  port does not carry (`capi-pico-on-coop-engine.md` D7). **The port has no `open`**: each engine
  opens its own way (`wz_capi_core::drive::open_blocking`, `wz_capi_coop`'s `open`).
- **Two engines for the pico ABI, one for zenoh-c.** The tokio engine (threads, one runtime per
  session) and the cooperative engine (no runtime at all, stepped by the caller or by two threads,
  under one lock).

## 4. Decisions, and the one hypothesis

- **D1 (hypothesis, tried in section 5 before it is decided). The seam is the port.** The
  `zenoh` crate is an API layer over `wz-capi-port`, as the pico ABI is. The reason: it is the
  only choice that puts the session's state (consolidation, pending replies, local delivery,
  declaration replay, the capacity model) in ONE place, the engine's, and leaves the top crate
  with handles and conversions. The strongest argument against it is upstream's own: `IRuntime`
  plus `Primitives` is already the join, upstream's session module is already generic over it, and the hard
  paths are all bookkeeping in that file, whose behaviour upstream has tested for years; deriving
  it and giving it an engine-backed `IRuntime` would inherit that behaviour, and the port as it
  stands is smaller than what the Rust API asks. Both are true. The first rejected alternative
  (derive upstream's session module over a wz `Primitives` that carries the messages into the FSM) keeps
  two copies of the session tables, which C13a refuses and which would disagree on the first race.
  A third form is open and is what the spike measures against: derive `api/`, **delete from it
  every table the engine already owns** (local delivery, pending queries, declaration replay) and
  put the engine-backed operations behind `IRuntime` where upstream's seam already is. Which of
  the two forms the port grows into is decided by the numbers of section 5, not by this note.
- **D2. The crate has data modules and behaviour modules, and the line between them is drawn
  per module before Z0.** *Data modules* hold no engine and are DERIVED from upstream's files with
  the notice block (`scripts/lib/family_notice_gate.py`), held by the same differential tests as
  the lower crates. A first count by module prefix puts 289 of the 709 default lines (41 percent)
  in `bytes`, `key_expr`, `sample`, `qos`, `handlers`, `config` and `time`; **the count is a
  starting guess, not a classification**, because two of those modules reach the session:
  `KeyExpr` holds an `Arc<KeyExprWireDeclaration>` whose `session` is a `WeakSession` and whose
  drop undeclares the prefix, and `Sample` holds a `KeyExpr`; `Session::new_timestamp` and a
  `Sample` built from an engine frame are behaviour. The declaration is made an erased anchor
  (the port's `WireKey::keeping(Arc<dyn Send + Sync>)` is that shape), so a data module names no
  engine; where it cannot be erased the path is a behaviour path.
- **D3. A handle is an id and an `Arc` of the engine, and dropping it undeclares.** `Publisher`,
  `Subscriber<H>`, `Queryable<H>`, `Querier`, `LivelinessToken`, `MatchingListener` hold the id the
  port returned and the session; `background()` hands the lifetime to the session; `close()` is the
  engine's race-free close. A user callback is wrapped as a factory and released outside every
  engine lock.
- **D4. Builders are data and resolve through the engine; a blocking resolve inside a callback
  must not deadlock.** `Resolvable`, `Wait` and `IntoFuture` are upstream's contracts (landed in
  `zenoh-core`). The future form completes from the engine's callback through a channel that needs
  no executor of the user's. The blocking form is a problem of its own: the tokio engine with
  `FaceDrive::Serial` and the cooperative engine run every callback on the one thread or under the
  one lock, so `get().wait()` inside a subscriber callback blocks the thread that would deliver
  the reply. (`FaceDrive::PerFace`, zenoh-c's drive, runs each face on a thread of its own and
  is the likely default for a Rust session; the point is to test it, not to assume it.) Upstream
  avoids it with `block_in_place` on its multi-thread runtime. The rule is
  fixed in Z1, with a test that does exactly this on each engine, and an engine that cannot
  satisfy it refuses the combination at open with a named error; it is never left to hang.
  The cooperative engine meets it on its pool of owners. A session read by one owner, or by the
  program's driver, refuses each such wait by name (`docs/design/tokio-engine-exit.md`, 3.8).
- **D5. Which engine, and how it is selected, is decided before Z1.** The Rust crate must open a
  session and the port does not open one. Decision: the `zenoh` crate depends on ONE engine per
  build, chosen by a Cargo feature declared in the build configuration's one declaration
  (`deploy/wz-config.toml`), the
  tokio engine by default (it is the one with faces, scouting and the router data plane) and the
  cooperative engine as the selection that the pico work already measures. The port gains an
  `open` of its own only if both engines can implement the same signature without a downcast;
  until the spike says so, `zenoh::open` names the selected engine's open through a small trait
  in the top crate, not in the port. Pools: the tokio engine already has `WzRuntime` and the
  per-session runtime comes from `wz-capi-core`; the cooperative engine has none. The fold onto
  the family's `zenoh-runtime` pools (landed) applies to the tokio engine's two creation points
  and is a deliverable of the first slice that opens a session; it does not apply to the
  cooperative engine.
- **D6. `Config` maps onto the engine by a table; a key that has an effect and is unmapped is
  refused at open.** Each key of `zenoh_config::Config::keys()` is in one of three states kept
  beside the code: mapped to a policy, accepted because it changes nothing wz has, or refused with
  an error naming the key. A test walks every key of the default configuration, so a key added by
  a pin bump fails until it has a state. The keys that tests of upstream exercise (acl,
  authentication, low pass, downsampling, qos overwrite, namespace, admin space, open time,
  connection retry, tcp buffers) are named in the table as owned by a later slice or as refused;
  none is left to fall through. **Namespace is not an API path**: upstream implements it as an
  `EPrimitives` decorator pair that rewrites every key crossing the face, local delivery included,
  with a table of pending declarations. wz has it only inside the tokio engine's transport
  (feature `routing-namespace`). It enters as an engine policy, off by default and
  landed with a pair of behaviour tests, in its own slice, not as an operation of the port.
  **Four keys are a session's and not the engine's** (`SESSION_HONOURED_KEYS` in the runtime's
  reader): `qos/publication`, `transport/shared_memory/mode` and the promotion's
  `message_size_threshold` and `messages`. Upstream applies each in its session or its runtime,
  above the transport. The reader reads them once, the open plan compiles them once into the
  session's `SessionDefaults` (`wz-open-plan/src/session_defaults.rs`), the open carries that
  value into the registry or the node, and the C ABI and this crate apply it from there: the
  QoS of a put, a delete and a publisher by `PublicationQos`, the subsystem made at the end of
  the open by `init_shared_memory`, and the copy of a large payload decided by
  `ShmPromotion::admits`. Whether a session acts on each is a fact of its own build, so the state
  of these keys is asked with what the session reaches (`key_state(path, SessionReach)`): this
  crate reaches all four with `shared-memory` and `unstable`, and so does the zenoh-c ABI on its
  shared-memory arm with the unstable API, which copies a put, a query's value and a reply.
- **D7. Where upstream and the engine differ, the difference is stated and held, and the default
  is upstream's, as for every policy.** Each is a class of the differential test with the words of both
  behaviours. Known already: the engine's `interfaces` of a link is three-state where upstream's
  is not; the engine's `watch_faces` is "from now on" where upstream's link listener offers
  history.
- **D8. The crate is renamed in its first slice.** `crates/wz-zenoh` becomes the package `zenoh`
  when it declares its first public item (the data slice): the `[patch]` mechanism swaps by
  package name, and `family_notice_gate.py` ends the facade's exemption the same day.

## 5. The acceptance test of D1: a spike before Z0

No path of the crate is written until this has run, and it is the first work of the next slice,
written to be discarded. On BOTH engines, through the port, the three hard paths below are made
to work against a real peer, and each gap found is recorded as a port addition with its size:

- **(a) A querier with a matching listener and `matching_status`, by locality.** The port's
  listener counts `count_local: bool`; upstream's destination is a three-way `Locality`, and
  `matching_status` is a one-shot question with no filter id. Also `wait_callbacks()` on undeclare,
  which the port has no barrier for.
- **(d) Namespace.** A session with `namespace` set, local delivery included: it is the case that
  cannot be an operation of the port, so it shows whether a policy at the face boundary fits the
  seam.
- **(e) `Session::info().links()` with `link_events_listener(history = true)`.** The engine's
  `face_snapshots` and `watch_faces` are two calls; history needs one atomic call, and
  `auth_identifier`, `priorities`, `reliability` and `is_streamed` are not in the engine's
  link record.

The result is a table: per path, backed / needs an addition (with the signature) / no model. D1 is
accepted if the additions are operations that both engines can implement and that the two C
ABIs leave unchanged. It is **rejected** if the additions grow the port into a copy of
`Primitives` plus the session tables, and the third form of D1 (derive `api/`, delete the tables
the engine owns, put the operations behind `IRuntime`) is then written up and reviewed the same
way. The spike also measures what each form costs in lines of the top crate, since C13a asks for
the form that is smaller and not the form that is nearer.

### 5.1 The first pass: read, not run (2026-10-25)

The first pass read the three paths against both engines' code and recorded what each needs. It
did not run a peer; a path that was only read is marked so, and Z1 is where the first of them is
run. What it found:

| path | what the engines have | what the port or the engines must gain |
|---|---|---|
| (a) matching, by locality | Both engines compute a match as a peer's declaration, or with `count_local` one of the session's own (`wz-capi-core/src/faces.rs`, `plane_matches` in `wz-capi-coop/src/engine.rs`); the cooperative engine's criterion already carries a `Locality`. | `count_local: bool` becomes a `Locality` (`Any`, `Remote`, `SessionLocal`): a `count_remote` half beside the existing `count_local`, in one place per engine. A one-shot `matching_status(plane, key, locality)`: the engines read the same two halves for a listener, so it is a read of existing state. `wait_callbacks()` on undeclare has no barrier in either engine (the registry removes the entry and the face's watch, then returns while a delivery may be in flight): it needs a delivery epoch and is the one item here that is a new concept, tied to D4. |
| (d) namespace | `wz-session-core` already carries the decorator (`namespace::apply_egress` and the stateful `NamespaceIngress`, feature `routing-namespace`), written as the mirror of upstream's; the tokio engine wires it. In upstream the decorator sits between the session and its face and rewrites wire expressions only, so a session's own publishes reach its own subscribers with the keys the user wrote: the namespace is visible on the wire and nowhere else. | No port operation: an open-time option, read at the face boundary where the decorator already sits. The cooperative engine does not wire `routing-namespace` (its manifest has no such feature), so on that engine the key is refused at open by the table of D6. That is the first case where the two engines differ in what they can open, and it is a reason the D6 table is per engine. |
| (e) links and history | Both engines implement `face_snapshots`, `watch_faces` and `unwatch_faces`; a link carries `src`, `dst`, `kind`, `interfaces`, `mtu` and `group`; `is_streamed` is a method of the kind, and zenoh-c's reliability is derived from it. | `auth_identifier` and the QoS `priorities` are not in the link record: two optional fields added to `LinkSnapshot` (a type of `wz-session-core`, so the C ABIs ignore them). History needs one atomic call that returns the snapshot and the watch id under one lock, which the two separate calls cannot give; it is an addition to the port with a provided default. The three-state `interfaces` stays a D7 class. |

Reading of the table. Every addition is an operation or a field that both engines can implement
from state they already hold, with a provided default so that the pico ABI is unchanged, and none
asks the port to carry a session table. The exceptions are the delivery barrier of (a), which is
new and small, and the cooperative engine's lack of the namespace policy, which is a refusal and
not a gap of the seam. On this reading D1 stands for these three paths and is NOT yet accepted:
the evidence is a read, the paths of Z2 to Z4 are harder (the zero-copy payload, the held query,
consolidation by the caller), and the third form of D1 stays the fallback. The decision is taken
again at the end of Z3, from the list of port additions the slices produced and what each cost,
and D1 is dropped if that list has grown to the size of `Primitives` and the session tables.

### 5.2 What Z1 meets first: the open (read, 2026-10-26)

Z0 is landed, so the next thing the crate needs is a session, and the read of what an open takes
found that the port is not where it starts. The port has no `open` (section 3); the open that a
program of upstream's API means, `open(Config)`, is made today in one place only, and that place
belongs to the zenoh-c ABI:

- `z_open` (`wz-capi-c/src/session.rs`, 300 lines from `open_session`) reads a stock zenoh
  config through `ZenohNodeConfig::from_json5` (`wz-open-plan/src/zenoh_config.rs`, which is
  already the table of D6: it names the keys it honours and keeps the lists of those it does not
  as `UNHONOURED_BEYOND_WZ` and `UNHONOURED_READER_GAP`, graded by a gate), decides the role,
  the endpoints to dial and to listen on, the groups, the scouting plan, the gossip policy, the
  authentication and the traffic policy, the TLS material, the offer of the handshake and the
  clock, and calls `wz_capi_core::drive::open_blocking` with an `OpenStance` of fifteen fields.
  What it returns is a `SessionState`, which the port reaches as a `SessionDrive`
  (`wz-capi-core/src/engine_port.rs`) and whose `shared` registry implements `SessionEngine`.
- Of those 300 lines, the ones that belong to the C ABI are the reading of a `ConfigState` (the
  C program's inserts), the error codes (`Z_EINVAL`, `Z_ENETWORK`, `Z_ENULL`) and the shared-memory
  provider hung on the session as its extension. The rest, about 230 lines, takes a document and
  answers a stance or a refusal, and names nothing of C.
- The crate's feature set already forwards upstream's names (`transport_tls`, `auth_pubkey`,
  `transport_compression`, `interceptors`, `scout`, `peer`, `gossip`, ...) down to `wz-capi-core`
  and `wz-runtime-tokio`, each on by default exactly when it is in zenoh-c's default set.

- The open already takes `mode: router`: the role is read from the document (`WhatAmI::Router`),
  a router's default listener is `tcp/[::]:7447`, its open is held for `scouting/delay` in full
  (R3125) and its clock stamps by default. So the decision Z1 was to take about router mode, carry
  it or record that half of Z8's gate does not apply, is taken by the existing open: it is carried,
  and Z1b has to test it, not build it.

So D5 is answered for the tokio engine by what exists, and D6's table is not to be written: it is
the reader above, and `zenoh::open` must be a second client of it. Two ways to be one:

1. **Copy the 230 lines into the top crate.** Fast, and it is two copies that disagree on the
   first config key anyone adds; it is what C13a refuses.
2. **Lift them out** into a function that takes the document, the dialled endpoints and the role,
   and answers `Result<OpenedSession, OpenRefusal>` with the refusal's class (the config is
   invalid, or the network could not be reached), beside the reader that `wz-capi-c` and the top
   crate both name; `z_open` shrinks to its C half and maps the refusal to a code. This changes a
   landed ABI crate, so its comparison lanes against zenoh-c are what show that nothing moved.

The second is chosen, and its form is the textbook one, three layers with one direction of
dependence, not a function moved:

1. **A plan, as a value.** `OpenPlan` is what a document means: the role, the endpoints to dial
   and to listen on, the groups, the scouting and gossip policies, the authentication and traffic
   policy, the offer of the handshake, the clock, and the capabilities the document REQUIRES
   (a listener, a group, access control, a namespace). It is made by a pure function of the
   document (no socket, no thread, no clock), and its refusal is typed: each variant names the key
   path that caused it. A pure plan can be tested on every role and every refusal without a
   network, compared against upstream's own validation of the same document, and printed.
2. **An engine factory.** `open(plan)` is an operation of an engine, not of a client: each engine
   declares the capabilities it can honour and answers a plan that requires more with the typed
   refusal naming the key (the cooperative engine has no namespace, which is how D6's table comes
   out per engine). The tokio engine's factory is `open_blocking` with the stance made from the
   plan; the cooperative engine's is `wz_capi_coop::open`. The trait joins the port when the
   second engine implements it, as the port's own rule says; until then the tokio factory is a
   function beside the plan.
3. **Clients that map.** `z_open` maps a refusal to `Z_EINVAL` or `Z_ENETWORK`, `zenoh::open` maps
   it to upstream's error text, and neither holds a line of config logic.

The lift is proved by a characterisation first: the outcomes of the current `z_open` on a corpus
of documents (every role, every refusal named in the 300 lines, the build's missing features) are
recorded before the move, and the same corpus must give the same outcomes after it, beside the
lanes that run `z_open` against zenoh-c.

Z1-pre is the first layer and the tokio factory, with `z_open` calling both. It landed as
`wz_capi_core::open_plan` (feature `open-plan`, on in the core's default set and named by the
zenoh-c ABI; the pico ABI leaves it off and compiles none of it): `OpenPlan::resolve(role,
stated endpoints, document)` is the pure reading with twelve typed refusals that each name their
key (`OpenRefusal::key`), `AbiChoices` carries what is an ABI's and not the document's, and
`OpenArguments::run` is the tokio factory. The corpus of the characterisation is
`wz-capi-c/tests/open_refusals.rs` (nine refusals, recorded on the code before the move and held
after it) and the plan's own golden descriptions, which hold no secret. Two readings are still the
caller's: the C ABI reads `connect` and `listen` from its flat key store, and Z1a will read them
from the document's own resolution; a difference between the two for a table-form endpoint is a
behaviour question to record when Z1a meets it, not one to change silently. The top crate then
takes the engine by a feature of the build (D5) and reaches the session by the port, as the pico
ABI does, for everything but the open itself.

Z1 is therefore cut in four, each landing whole: **Z1-pre** the lift; **Z1a** `Session`, `open`,
`close`, `is_closed`, `zid`, `id`, `config` over it, with the anchor of the key expression
implemented and the default handlers' size read from `Config`; **Z1b** the router mode and the
refusal of every key that has an effect and is unmapped (the test of D6 over the default
configuration); **Z1c** `info` and the rule of D4 with its test on this engine. The cooperative
engine is selected by a feature in Z1a as a refusal that names the feature, and gets its own open
when the port gains one (its `open` is `wz_capi_coop::open`, with its own arguments).

## 6. The slices, in order (after the spike)

Each lands whole with its surface lines, tests and faults in one round.

- **Z0. The data modules and the rename**, in parts, because the modules are not as separate as
  D2 hoped. Measured on the pinned source by what each file names of the crate: `bytes` names
  nothing (only links in its documentation); `encoding` names `bytes`, `query` and `sample` only in
  its documentation; `key_expr` names the session in ten functions that are all `pub(crate)`;
  `selector` names `Query`; `sample` names `builders::sample`, `handlers`, `key_expr` and the
  publisher's `Priority`; `handlers` names `pubsub`, `query` and `session`; `cancellation` and
  `config` name only themselves. So the first part is exactly the closure that names nothing:
  - **Z0a (landed).** The rename of `wz-zenoh` to the package `zenoh`, the `bytes` module (`ZBytes`,
    its reader, writer and slice iterator, `OptionZBytes`, `Encoding`) and the `shm` module without
    its provider state: 59 of 709 default lines, 115 of 1,025 in the shared-memory arm, 13 injected
    faults, the family notice gate taking the top crate (its resolution arm now reads the top crate
    from `zenoh/` of upstream and not from `commons/`). The shared-memory arm is tested in
    `conformance/differential-shm`, because with `shared-memory` the protocol's types change and
    one package takes one setting of a feature. The doctests are off in the manifest until `open`
    has a body, with the reason beside the switch.
  - **Z0b (landed).** `cancellation`: the token of the `unstable` arm (`CancellationToken`) and, with
    `internal`, the group under it (`SyncGroup`, `SyncGroupNotifier`). It was filed under Z6b in the
    first draft; the measurement above puts it here, because it names only itself, and Z6b keeps the
    timestamp stack. 7 of the `unstable` lines and 7 of the shared-memory arm's, 7 injected faults
    (one test gap found and closed: a failed cancel must not wait for a notifier that is held). The
    helpers upstream calls from the builders of `get` are unused until Z3, so the module carries
    `allow(dead_code)` with the reason beside it.
  - **Z0c, `config` (landed).** `Config` (read from a file, the environment or a JSON5 string;
    keys read, inserted and removed; the items of an array by their `id=`; with `unstable` the
    deserializer and the `Deref` to the crate under it) and its notifier (`unstable`, with
    `plugins` its subscription), over `zenoh-config`; the root re-exports `Config`, `Resolvable`,
    `Resolve`, `Wait`, `Error`, `Result` and the two log initialisers, because a signature's
    return type names `zenoh::Result` only where that re-export exists (the surface gate showed it
    by reading `zenoh_result::ZResult` where upstream has `zenoh::Result`). 30 of the default
    lines and 43 of the `unstable` and shared-memory arms' lines, 11 differential tests and 11
    injected faults (one test gap found and closed: a key with no `field=value` is not an array
    operation and must tell nobody). The example in the documentation of `Config` is a 967-line
    file of upstream's, copied, and a test holds the copy byte for byte to the pinned crate's.
  - **Z0c, `handlers` (landed).** `Callback`, `CallbackDrop`, `IntoHandler`, `DefaultHandler`, the
    FIFO channel with its iterators, future and stream, and the ring channel, which names nothing
    of the session but the size of its default channel: of `session.rs` only that one constant is
    here (the file is a partial derivative, and says so in its header), and the other three sizes
    come with the slices that read them. 89 lines of each arm, 12 injected faults, none missed.
    The callback helpers upstream calls from the builders (`set_on_drop`, `call_with_message`) are
    unused until Z2 and Z3, so the module carries `allow(dead_code)` with the reason beside it.
  - **Z0c, `key_expr` and `selector` (landed).** `KeyExpr` with all its constructors and
    conversions and `Selector` with `ZenohParameters`, over the crate that holds the language. The
    wire declaration of a key is the erased anchor of D2: where upstream's declaration holds a
    `WeakSession`, this one holds a `Weak` of the trait `WireAnchor` (declare a prefix, undeclare
    one), which the session of Z1 implements, so the module names no session. This is a change of
    upstream's file and not a copy with a header: the functions that took a `&Session` take the
    anchor of one, `UndeclarableSealed` joins `Session::undeclare`, and `From<&Query> for
    Selector` joins `Query` in Z3. The public module `query` is partial and says so. The keyexpr
    crate gains `get_nonwild_prefix`, an item of its `internal` arm that `KeyExpr` needs. 59 of
    the default lines and 79 of each other arm's, 8 differential tests, 7 unit tests of the anchor
    with a session that is a counter, and 14 injected faults, none missed (one canonizer
    difference of the keyexpr crate, recorded where it was found, kept out of the strings).
  - **Z0c, `sample` and the quality-of-service types (landed; Z0 is complete).** `Sample`,
    `SampleBuilder`, `SampleFields`, the kind and the locality of a sample, `SourceInfo`, the
    priority, the modules `qos`, `time`, `timestamp_stack` and the identifiers of `session`, and the
    `internal::traits` the builders implement. The closure was wider than the two files: `Sample`
    reads the priority, which upstream keeps in the publisher's file, and the timestamp stack, which
    keeps a function that asks a runtime for the node's clock. So `publisher.rs` is here as a
    partial derivative holding the priority only, `timestamp_stack.rs` is here without
    `push_ts_interception` (Z6b), `builders/sample.rs` without its two `internal` conversions of a
    publication builder (Z2), and `session.rs` still only holds its one constant. 90 of the
    default lines and 163 of each other arm's, 6 differential tests (one of them runs
    `from_message` as the runtime of a session does, over 336 combinations of frame, quality of
    service, reliability and stack) and 16 injected faults, none missed. With this part the data
    modules of upstream's crate are all here; what remains is behaviour, and it starts at Z1.
- **Z1. Open, close, identity, config table, the choice of D5 and the rule of D4.** `zenoh::open`,
  `Session::zid`, `close`, `is_closed`, `id`, `config`, `info` (routers and peers only). The
  first slice that names an engine. Router mode is decided HERE and not later: 15 of upstream's 31
  tests open one, so a refused `mode: router` means the Z8 gate cannot be met, and the decision
  is either to carry router mode in the top crate through the engine's router data plane
  (`docs/router-data-plane-scaling.md`) or to record that half of the gate does not apply.
  Cut in four after the read of section 5.2: Z1-pre (lift the open out of `z_open`), Z1a, Z1b, Z1c.
  - **Z1-pre (landed).** See section 5.2: `wz_capi_core::open_plan`, the plan and its twelve
    refusals, `z_open` mapping them.
  - **Z1a (landed).** `zenoh::open` and `OpenBuilder`, `Session` (clone, equality, drop, `close`,
    `is_closed`, `zid`, and `id` with `unstable`), `CloseBuilder` and `SessionClosedError`, over
    the tokio engine selected by the feature `engine-tokio` (D5; a build that selects none says so
    at `open`). `Session::open` reads the `Config` as the plan's document, with the mode and the
    id stated, and the engine's `open_blocking` runs it; the handle is `Arc<SessionInner>` with a
    count of the handles, so the last one dropped closes the session whatever else holds it, and
    the session implements the anchor of the key expression (`WireAnchor`: `acquire_keyexpr` and
    `release_keyexpr` of the port). A close joins the engine's threads, so it runs where blocking
    is allowed (`ZRuntime::Net.spawn_blocking`) and `wait_callbacks` changes nothing. The
    features `transport_tcp` (the configuration's default listening endpoints) and
    `transport_udp` join the manifest and its default set. 25 of the default lines, 27 of the
    `unstable` and the shared-memory arms', 6 differential tests (the last handle, the lifecycle
    seen from a port that stops answering, the identity, the asynchronous close, the refusals in
    upstream's words) and 12 injected faults, none missed after two gaps were closed (equality by
    id, and a listening endpoint stated twice). Two differences are held, both of the cause of a
    failed open: a session that listens and dials, and a listener that cannot bind, report
    `LinkFailed` where upstream reports what the operating system answered, because the engine
    says that a link did not open and not which or why. The D5 fold of the engine's two runtime
    creation points onto the family's pools is not done here: the engine keeps its thread per
    session, which is what the C ABI measured, and folding changes the join of `close`; it is a
    slice of its own. The router's role mapping is held by Z1b, where a router is opened and
    observed.
  - **Z1b (landed).** The decision the slice was named for, and the table of D6. A router is
    **refused by its key** (`mode` = "router"): measured with upstream's own nodes on the other
    side of a real connection, the engine's acceptor announces a peer's role to a node that dials
    it whatever `mode` says, and a router is the router data plane, which a session does not carry;
    announcing the role without being one would be the silent fallback this note refuses, so 15 of
    upstream's 31 tests that open a router are, for now, the half of the Z8 gate that does not
    apply, recorded as such and held by a differential line that holds the words of both. D6 is
    `wz_capi_core::open_plan::key_state`: every leaf key is mapped (the engine acts on it, from the
    reader's list), inert (upstream does nothing with it either) or unmapped (upstream acts and the
    engine does not), the plan reports the keys a document states that the engine does not act on,
    the C ABI accepts them and `zenoh::open` refuses the unmapped ones whose value is not the
    default, by name; a test walks every leaf of the default configuration and fails on one with no
    state, which found five (the inline base64 certificate keys, which a running zenohd does not
    serialise and the reader's lists, adjudicated against it, therefore lack) and now names them. The
    differential gained the roles: each of this crate's nodes opens beside an upstream node, and the
    upstream node reports what it sees (`routers_zid`, `peers_zid`, the transports with their role
    and qualities), with a control that runs upstream's nodes as the subject. It found what the
    first slice's tests could not: the sessions opened but dropped every connection, because the
    manifest took the engine without `transport-qos` while the session offers QoS as upstream's
    default does (the C ABI names the capability for this reason, and the manifest of this crate now
    names the same set); a "listening" check that a port answers proves nothing, since the kernel
    completes a handshake no one accepts. 8 differential tests, 6 injected faults of this slice and
    the 12 of the last, one fault that did not compile run again.
  - **Z1c (landed; Z1 is complete).** `Session::info` and `SessionInfo` with `zid`, `routers_zid`
    and `peers_zid` and their three builders, over the registry's list of established peers and the
    role each announced (a link whose handshake has not completed is not listed, and a closed
    session has none, as upstream's has no transport left); the locators, transports, links and the
    listeners of their events are the `unstable` arm and slice Z6a. 21 of the default lines and the
    same of the other two arms, 5 injected faults none missed, and the roles of the differential
    now read the other direction as well: each node of this crate reports what its own `info` sees
    of the upstream node it is connected to, equal to what an upstream node of the same role
    reports, with the control (upstream's nodes as the subject) asserting the shape. **The rule of
    D4 is fixed and its test is not in this slice**, because no entity that takes a callback exists
    until Z2: a callback of a session of this crate runs on the thread of the face it arrived on
    (`FaceDrive::PerFace`, the choice `open` makes), so a blocking resolve inside it holds up that
    link and no other, and does not hold up the face that carries the answer unless it is the same
    one; the test that does exactly this, a `get().wait()` in a subscriber's callback with the
    answer arriving on another face and on the same one, is written with the first callback in Z2
    and Z3. One behaviour differs from upstream's and is kept: `info` resolves without blocking
    (upstream's blocks in place on a runtime and panics on a current-thread one).
- **Z2. Publish and subscribe.** `put`, `delete`, `declare_publisher`, `declare_subscriber` with
  the handlers the surface has (callback, callback with a drop, the default handler, fifo, ring),
  QoS, attachments, encodings, localities, express, congestion control, `new_timestamp`, the
  zero-copy payload (`ZBytes` over the engine's received bytes, which no adapter does today),
  `declare_keyexpr` and `undeclare` (a key declared by another session is an error upstream).
  Cut in four, each landing whole: **Z2a** the declaration of a key, **Z2b** `put` and `delete`
  from the session (the publication builder with its setters), **Z2c** `declare_subscriber` with
  the five handlers and the test of D4, **Z2d** `Publisher` and `declare_publisher`.
  - **Z2a (landed).** `Session::declare_keyexpr`, `Session::undeclare` with `Undeclarable` and its
    sealed trait, and the impl for `KeyExpr`, over the anchor of Z1: a declared key is held by
    the engine once per holder (`acquire_keyexpr`) and let go with the last, and a key declared by
    another session is an error. Two things differ from upstream's file on purpose. The
    undeclaration of a key holds its anchor, where upstream's borrows the session, because a
    handle here is made by the call that undeclares; and the anchor lets go of a hold whose
    engine id does not fit the sixteen bits of the wire and uses the key whole, where taking the
    hold and returning no id would leak it (the engine counts in sixty-four bits and no test can
    reach an id that large, so the branch is argued and not run). Upstream retracts only when the
    caller holds the one reference, so `undeclare` of a key that has a clone leaves the
    declaration to the last clone; a unit test holds that. The differential reads 17 lines of
    transcript on each side (the error texts included, down to the id upstream numbers the first
    declaration with) and the engine's table is read by unit tests only, because upstream shows no
    such table. 3 of the default lines and the same of each other arm, 5 injected faults, none
    missed.
  - **Z2b (landed).** `Session::put` and `Session::delete`, with the publication builder and every
    setter it has (encoding, attachment, timestamp, source info, quality of service, locality,
    reliability), and `PublisherBuilder` as the struct the builder holds; what needs a
    `Publisher` waits for Z2d. One `Publication` value is what the engines are handed, so the
    conversion to the engine's options is the whole of an engine's part (`publish_options`,
    `wire_key`). A key declared on the session goes on the wire as its declaration and what
    follows it. Left out on purpose: the timestamp instrumentation of a message is refused by
    name until Z6b has a model for it, and the `qos/publication` overrides of the configuration
    stay refused at open. The differential has an upstream subscriber on a real link receive what
    each side publishes, 14 operations (13 delivered, one only to the session, one refused), and
    a second test where the session holds a clock. A declared key is kept until the samples are
    seen: its retraction travels at the control priority, which a link serves before the data
    priority, so a retraction sent right behind a put may overtake it, in upstream's pipeline as
    in the engine's (the engine's barrier before a control message hands the earlier frames to the
    link's writer, which then picks by priority; it does not hold the control frame behind them).
    That is the engine's, not this slice's, and is carried. 32 of the default lines and 36 and 36
    of the other two arms, 8 injected faults, none missed.
  - **Z2c (landed).** `Session::declare_subscriber` with the builder (`callback`, `callback_mut`,
    `with`, `background`, `allowed_origin`), `Subscriber` and its undeclaration, and the five
    handlers over them. The engine is handed a `Subscription` (key, scope and suffix on the wire,
    origin, the callback, a notifier for `wait_callbacks`, and what the engine keeps while it
    records the subscription: the declared key), and mints one callback per face; each one turns the
    engine's `SampleView` into a `Sample` (`sample_of`). A subscription is also written in the
    session's own list, so that `close` undeclares what is left and the channel of a subscriber
    ends with its session, as upstream's does (the engine itself keeps a sink after close).
    Two things are differences kept for later. The payload is copied out of the view
    (`ZBytes::from(vec)`); the zero-copy `ZBytes` over the received bytes of the roadmap waits.
    And `SubscriberState` is left out of the derived file, with only `SubscriberKind::Subscriber`,
    until Z4. D4 has its test: a callback on a remote and on a local delivery declares a key,
    declares a subscriber, puts and undeclares, and the blocking calls return. The differential
    has an upstream publisher send 12 operations (plain, settings, schema, low priority, stamped,
    sourced, two deletes, a declared key, a leaf of it, 70,000 bytes, best-effort) to a
    subscriber, and compares the 12 samples as text with the upstream subscriber's, then the
    origins and the closing. 25 of the default lines and 27 and 27 of the other two arms; of the
    10 faults injected, 9 were caught by a failing test; the sixth (an undeclare that never reaches
    the engine) hung the run and was stopped for memory, which is a hang and not a verdict, so it
    is open.
  - **Repaired (rounds 4100 and 4103), carried from Z2c: the engine's reception of a batch with
    two frames.** Upstream's pipeline puts a message of the other reliability in the open batch
    behind a second frame header (`io/zenoh-transport/src/common/pipeline.rs` @ `BatchError::NewFrame`).
    The engine's reception took the payload of a frame as the tail of the batch (`parse_unit`, the
    frame arm, in `crates/wz-session-core/src/inbound.rs`) and `parse_frame_payload` absorbed an
    unknown message id into the remainder, so what followed the first frame was lost. A burst of 12
    operations from an upstream peer with one best-effort put among them arrived as 7; with a pause
    after it, 11; with the best-effort put last, 12. Zenoh's codec ends a frame at the first
    message it cannot read and reads the next transport message, and so does the engine now: the
    walk of a frame's records stops before a transport message id, and what follows is the next
    unit of the batch, parked for the driver on the copying path (round 4100) and read on from
    that offset on the in-place path (round 4103). The best-effort parse that the capture tools
    use ends a frame there too now, and says where the next message begins
    (`BatchParse::next_message_at`); a frame the SN gate refuses no longer takes the rest of its
    batch with it; `conformance/differential/tests/zenoh_rx_batch.rs` holds both readers of a batch
    to upstream's codec. The differential of the session sends its best-effort put in the order
    the other scenarios publish (behind the sourced put, ahead of the deletes): it had been sent
    last because the scenario did not finish when it was moved, and that hang was the node's
    deadlock repaired below, not the reception. With no allocator the receive reads the second
    frame in the iteration of the datagram (`slot_frames_without_alloc`, `wz-session-lwip`). A
    datagram of two frames through the loops
    of the profile with no allocator is held by
    `what_follows_a_second_frame_header_in_a_batch_is_dispatched` (`wz-session-lwip`), on the
    copying loop, the in-place loop and the in-place loop on the fixed backing: the copying loop
    parks what follows the first frame and reads it as the next unit, one iteration later.
  - **Found in round 4109: the differential of the session (Layer E18, `zenoh_api_session`) was
    red from round 3928, when a listening peer began to open as a node, and nothing ran it.**
    Twelve of its twenty-five tests failed and one did not finish; they compare the API on the
    engine with upstream's, and the node engine had gaps the session engine did not. Repaired
    here, each with a test that failed before: a best-effort publication left the node
    reliable (the forwarder took `reliable = true` for every publication of the node's own
    session); a delete of the node's own session carried no time (a router relays a delete
    unstamped, and a session stamps its own); a key declared on a node could not be undeclared
    (the node declared none and so held none: it keeps a count of the keys declared now, and
    names every key whole on the wire); the configuration test held the pin's old version
    (`v1.10.1-`); and the held difference of a listener that cannot bind named words the
    engine no longer says. Open: the node records no timestamp stack on a query or a reply and takes its own clock, not the
    session's custom one, for the route point; a token undeclared by a peer stays in the node's
    liveliness history; the matching status of a querier says there is a remote queryable when
    there is none; and the burst of an upstream publisher is not received to the end (the
    scenario does not finish, and the control with the old order does not either). Each of
    these is repaired below.
  - **Repaired after round 4109: a queryable of the node did not answer an upstream get.** A
    peer node sent every declaration to its peers as id 0 with the key inline, and a peer of the
    pin's peer hat keeps a face's queryables by the id they carry: for an id it already holds it
    takes the new info and keeps the first resource. The node declares its two admin queryables
    before the application's, so the peer knew the admin keys alone and routed no query to
    `demo/q/**`. A peer node now numbers what it leaves for its north, as the client of a router
    already did (`numbers_every_declaration_to`), and the differential of the queryable is
    equal to upstream's. wz peers among themselves hold with the numbers (the peer mesh tests).
  - **Repaired after round 4109: a token a peer undeclared stayed in the node's liveliness
    history.** A peer of the pin retracts a declaration by its id and sends the extension with the
    null key (`ext_wire_expr: WireExprType::null()`), which the node read as the empty string:
    a key, so the retraction of the empty key withdrew nothing and the id the peer declared the
    token under was never consulted. An empty key now names nothing and the retraction is
    resolved by the id, on the three planes (a subscriber and a queryable were held the same
    way). The differential of the liveliness tells the same as upstream's.
  - **Repaired after round 4109: the matching status of a querier said there was a remote
    queryable when there was none.** The node counted a queryable that merely intersected the
    key of the querier. The pin counts the queryables of a face only when their key includes it
    (`zenoh/src/net/routing/hat/broker/queries.rs` @ `ke.includes(key_expr)`), and the queryables
    of the session itself when the two intersect (`zenoh/src/api/session.rs` @ `fn matching_status_local`);
    a querier that asks for complete queryables needs a complete one that includes its key in
    both. The node now keeps the two rules, and the differential of the matching status of
    publishers and queriers is equal to upstream's.
  - **Repaired after round 4109: the timestamp stack of a query, a reply and a message carried
    the node's routing twice, and with the clock of the node where the session had its own.**
    The node records its routing on the stack of each face it hands a message to, and the
    session recorded its own routing as well, as the session of the other engine must; a
    session over a node now leaves the routing to it. The node records with the callback the
    session was opened with when it has one (`set_interception_source`), flagged as the
    application's, as upstream's runtime does, and it records none on a query the session asked
    of its own queryable or on the reply to it, which upstream answers without a router between
    them. The differential of the timestamp stack of messages, queries and replies is equal to
    upstream's. The receive of a reply is recorded as the node hands the reply to the session,
    on the thread that hands it (`ReplyIngress`, run by the sink of the node's face), where it
    had been recorded on the thread of the face after the next reply could have been sent;
    upstream records it as the reply arrives (`a_reply_a_query_holds_back_is_received_...`).
    The hook runs under the lock of the router, so it must not re-enter the session.
  - **Repaired after round 4109: the burst of an upstream publisher did not finish.** The
    scenario has a subscriber callback that uses the session that calls it (it declares a key
    and a subscriber, publishes, undeclares). A subscriber of the node's own session was called
    inside the route that found it, with the tables held for reading: the read of the thread is
    recursive and so does not let a writer in, and the declaration the callback made was a
    writer, so the callback waited for the read it held, and every later declaration on the node
    waited behind it. The hang was in `close`, `declare_subscriber` and anything else that writes
    the tables, once the callback had run. The callbacks of the subscribers of the node's own
    session are now called once the guard of the message or the publish that found them is
    let go (`DeliveryScope`, opened before the guard so that it ends after it), whichever way
    the message came: from the session's own put or from a link. The differential of the
    subscriptions is equal to upstream's. The queryables of the session were called inside the
    route of the query in the same way, and a query callback that declared on the node waited
    as the subscribers' did (`a_callback_of_the_nodes_own_queryable_may_declare_while_its_session_asks`
    was red); the route now takes the branch of the query's fan under the guard and owes the call
    (`QueryJob`), which is made with no guard held and takes the tables for reading again to send
    the replies and to end the branch. The route of a query takes the span it owes the call to as
    an argument, so no entry point can route a query with no span open and have the call made
    under the guard; a callback may ask the node a query and undeclare a queryable while a face's
    query is routed to it (upstream lets its tables go before it calls the queryables:
    `zenoh/src/api/session.rs` @ `drop(state);`).
  - **Z2d (landed).** `Session::declare_publisher` resolves into `Publisher` (the settings it was
    declared with, `put` and `delete` with their builders and aliases, `undeclare` and its
    `wait_callbacks`, a drop that undeclares, and the `Sink` of samples), and the key is declared on
    the session first, so a publication names it by the declaration. The engine is handed a
    `PublisherDeclaration` and holds it as the write filter of its subscriber plane, which already
    asks the peers as upstream's declaration does: one Interest for the key, now and for the
    future, with no aggregation, none when the publisher writes to the session itself
    (`interest_of`, held by a unit test because nothing on the API shows an Interest before the
    matching status of Z4). A session lists its publishers beside its subscriptions and lets go of
    them at close, which a unit test reads from the engine's answer for the filter. `resolve_put`
    now lives on the session's state so that a publisher, which holds the session by a weak
    reference, reaches it. Left out: the matching status and listener of a publisher and the state
    they keep, which are Z4's. The differential has a publisher of each side write to an upstream
    subscriber, 9 operations (the settings it says, the overrides of one publication, the
    destinations, a declared key, the sink, an undeclaration and the refusals of a closed session),
    and the transcripts are equal. One finding is upstream's: in a build with debug assertions an
    upstream peer that receives the Interest of another peer's publisher panics in its receive
    thread (`zenoh/src/net/routing/hat/peer/interests.rs` @ `fn send_current_subscribers(`, the
    assertion `ctx.src_face.region.bound().is_south()`) and poisons its routing tables; a release
    build skips the assertion and answers. The differential builds upstream's `zenoh` without debug assertions for that
    reason and says so in its manifest. 22 of the default lines and 25 and 25 of the other two
    arms, 9 injected faults, none missed (one was not seen until its test read the engine's answer
    for the filter).
- **Z3. Queries.** `get`, `declare_queryable`, `Query`, `Reply`, `declare_querier`, consolidation,
  targets, timeouts. (The cancellation token is already in, Z0b; the builders of `get` that take
  it join here.) Cut in three, each landing whole: **Z3a** `declare_queryable` with `Queryable`,
  `Query` and the builders of a reply, over `declare_queryable_on_wire` and the held query of the
  port; **Z3b** `get` with `Reply`, the consolidation, the target, the timeout and the builders
  that take the cancellation token, over `get_on_wire`; **Z3c** `declare_querier` with `Querier`
  (its matching status is Z4's). Z2 asked the port for no addition, and the decision of D1 is
  taken again at the end of Z3 from the list of additions Z3 asks for.
  - **Z3a (landed).** `Session::declare_queryable` with its builder (`callback`, `callback_mut`,
    `with`, `background`, `complete`, `allowed_origin`), `Queryable`, its undeclaration, `Query` with
    every accessor and the builders of a reply (`reply`, `reply_del`, `reply_err`, with the
    encoding, attachment, timestamp, source information and express setters), and
    `ReplyKeyExpr`. The engine is handed a `QueryableDeclaration` and mints one callback per face;
    each makes a `Query` that holds the engine's hold on the request, as a closure that answers
    with a reply in this crate's types (`Answer`) and lets go of the hold when it drops. So a
    query may be answered after its callback has returned, from any thread, and it is over, its
    final goes out, with the last copy of it: a unit test holds that. The reply names the
    session and the queryable as its responder, which the engine does not do by itself, and
    refuses a key that does not meet the query's unless the query accepts any, in upstream's
    words. A session lists its queryables and lets go of them at close, which ends the channel of
    one, as a subscriber's does. The port gained no operation: `declare_queryable_on_wire` and
    the held query were there, and the crate names the port's crate beside the engine's, for the
    held query is not re-exported. One observation, read and settled in Z3b: two queryables of a
    session on one key seemed to answer a query once. Both are handed it, as upstream hands a query
    to every queryable of the session whose key meets it whatever the target (the target chooses
    among peers, not among one's own); the single reply was the consolidation a get has by
    default, which makes two replies on one key one, and a unit test counts the deliveries and
    both consolidations. Left out: the timestamp stack of a query (Z6b), the request,
    target and consolidation of a get (Z3b). The differential has an upstream node ask the
    queryable of each side eight queries over a link (the parameters, a body with its encoding
    and attachment, every form of reply, a disjoint reply refused and accepted, an answer given
    late from another thread, the options of a query, and nobody to answer) and the transcripts,
    the queryable's and the asker's, are equal. 73 of the default lines and 80 and 80 of the other
    two arms, 8 injected faults, none missed.
  - **Z3b (landed).** `Session::get` with `SessionGetBuilder` (`callback`, `callback_mut`, `with`,
    `payload`, `target`, `consolidation`, `allowed_destination`, `timeout`, `accept_replies`, the
    encoding, attachment, source information, quality-of-service and cancellation-token
    builders), `Reply`, `ReplyError`, `QueryTarget`, `ConsolidationMode` and `QueryConsolidation`,
    and `From<&Query> for Selector`. The engine is handed a `QueryRequest` and mints one callback
    for each leg of the get (one to each peer and one to the session's own queryables); the legs
    share the callback of the get, which is dropped with the last of them, and that is what ends the
    channel of a handler. The session resolves `Auto` once, as upstream does (to `Latest`, or to
    `None` for a time range), refuses a get on a closed session, and refuses a get that asks for
    the timestamp stack (Z6b). A cancellation token is tied to the get through the port's fan: the
    token's handler cancels every leg, and the token's wait ends when the callback is dropped. The
    default timeout is the configuration's `queries_default_timeout`. D4 has the other half of its
    test: a callback of a subscriber, of a queryable and of a get asks a get and waits for its
    replies. Three things in the engine were wrong and are fixed, each found by a test of this
    slice. A reply from a queryable of the session itself carried its error encoding as the id the
    responder gave, where one received over a link carries the packed form; the loopback now packs
    it. A get whose leg is the session's own queryables never expired, because only a face's drive
    swept its pending table, and a queryable may hold a query past the call that delivered it; the
    drive of the local plane now sweeps its own table and sleeps until its earliest deadline. And a
    `Timeout` that upstream's routing sends for a query it forwarded names no key, which the
    receive paths took for a reply they could not place and dropped; an error is not about a key,
    so both paths now deliver it. The port gains two defaulted accessors on `ReplyView`,
    `responder` and `qos`, with the same two fields on `InboundReply`, because the engine dropped
    the responder and the quality of service of a response (upstream's `Reply::replier_id` and
    the quality of service of a reply sample); that is the whole of Z3b's addition to the list D1
    is taken again from. Left out: the querier (Z3c), the timestamp stack (Z6b). The differential
    has a node of each side ask an upstream queryable 16 gets over a link (the parameters, a body
    with its encoding, attachment and source information, every form of reply, the target, a
    disjoint reply refused and accepted, an answer given late, a get never answered, the four
    consolidations over three versions of one value, the options, nobody to answer, an invalid
    selector and a get after close) and the transcripts are equal; the `Timeout` line says only
    that the get ended with one, because upstream's two expiries (the asker's and the asked
    node's routing) race and the asker is handed whichever is first. 51 of the default lines and 56
    and 56 of the other two arms, 13 injected faults, none missed.
  - **Z3c (landed).** `Session::declare_querier` with `QuerierBuilder` (the target, the
    consolidation, the timeout, `accept_replies`, the allowed destination and the quality of
    service), `Querier` (its key, quality of service and `accept_replies`, `id`, `get`,
    `undeclare` and its wait on the callbacks), `QuerierGetBuilder` (the handlers, the payload,
    the parameters, the encoding, the attachment, the source information and the cancellation
    token) and `QuerierUndeclaration`. A querier is declared as a write filter of the engine on
    the queryables plane, which keeps the interest in the queryables of its key and asks the peers
    for them as upstream's declaration does; the session lists its queriers beside its
    publishers and lets go of them at close. A get of a querier is `Session::query` with the id
    of the querier and a notifier of its callback group: the query holds a link (the port's
    `TokenLink`) for as long as it is under way, the session keeps a `Weak` of it with the
    querier, and an undeclaration cancels what is still there, so the queries of a querier end
    with it and their channels close, as upstream removes them from its table; the wait of the
    undeclaration on the callbacks holds for a callback that is running. What the querier's
    matching reads (`matching_status`, `matching_listener`) is Z4's, and so is which queryables
    count for a target of all-complete, which the filter does not take at declaration. The port
    gained no operation. The differential has the queriers of each side ask an upstream
    queryable the gets of Z3b through 13 queriers (their accessors, the options, a declared key,
    the consolidations, an invalid key, a get and an undeclaration after close) and the
    transcripts are equal. 40 of the default lines and 45 and 45 of the other two arms, 7
    injected faults, none missed (one did not compile at first and was redone).
  - **D1, taken again at the end of Z3.** The hypothesis is decided: the seam is the port. Of the
    list of additions it was to be taken from, Z2 asked none, Z3a none, Z3c none, and Z3b the two
    defaulted accessors of the reply view (`responder`, `qos`), a field each on the engine's
    inbound reply. What else Z2 and Z3 needed was behaviour of the engine that was wrong and is
    fixed there (the error encoding of a loopback reply, the expiry of a get answered by the
    session's own queryables, an error reply with no key), which is the argument for the seam: each
    was a defect of one place, found by a test of the top crate and mended in that place for every
    other client of it. The strongest argument against, upstream's own `IRuntime`, has not been
    needed: nothing in the top crate keeps a table that the engine owns, except the lists of ids
    that a close lets go of. Z4 takes up the list again with the one-shot matching status
    (`matching_status(plane, key, locality)`), which decision D1's table already names.
- **Z4. Liveliness and matching.** Cut in two, each landing whole: **Z4a** matching, **Z4b**
  liveliness.
  - **Z4a (landed).** `MatchingStatus`, `MatchingListener` with its builder (`callback`,
    `callback_mut`, `with`, `background`), its undeclaration with the wait on the callbacks, and
    the `matching_status` and `matching_listener` of `Publisher` and `Querier`, the status being
    read through the destination each was declared with and, for a querier, its target. A listener
    is declared on the engine by the session, which lists them and lets go of them at close, as a
    publisher and a querier undeclare theirs; a status that already matches is told before the
    declaration returns, and none is told that does not. The port gains two defaulted operations:
    `declare_matching_listener_in` and `matching_status`, which take a locality (the peers', the
    session's own, or both) where the existing listener took a flag, and nothing else; D1 stands.
    The differential found what the engine did not do as upstream does, and each is mended in
    the engine for the Rust API alone, as an opt-in that leaves the pico and C ABIs as they were.
    A face's watch counted what the session itself declared as well as what its peer did, so a
    listener of remote subscribers was told of a local one; the watch is now pinned to the peer's
    declarations, and the session's own are counted by the fold the listener asks for. Upstream
    counts the session's own subscribers and queryables whatever origin each accepts, where the
    engine counted by the origin as zenoh-pico does, and reads the declaration of such an entity
    as a change whatever its origin. And upstream's router tables count a queryable of a peer
    only when its key includes the querier's, complete or not, where its own session counts its
    own by intersection for an ordinary target (`zenoh/src/net/routing/hat/broker/queries.rs` @
    `ke.includes(key_expr)`); the criterion of the engine gains `remote_includes`, set by the
    options of the querier the listener is made through. The differential has an upstream node
    declare and undeclare subscribers and queryables (narrow, wide, apart, complete) and the node
    of each side declare its own, by every origin, and compares after each step the status of
    three publishers and three queriers and every status their listeners were told: the
    transcripts are equal when each change is given its own step, because upstream's listener
    reads the status when its task runs and so merges a change that is undone before then. 32 of
    the default lines and 33 and 33 of the other two arms, 11 injected faults, none missed (three
    were not seen at first or did not compile, and were strengthened or redone).
  - **Z4b (landed; Z4 is complete).** `Session::liveliness`, `Liveliness` with `declare_token`,
    `declare_subscriber` and `get`, `LivelinessToken` with its undeclaration, the builders of the
    three (the subscriber's `callback`, `callback_mut`, `with`, `background` and `history`; the
    get's `timeout` and, with `unstable`, `cancellation_token`) and the `lib.rs` module
    `liveliness`. A liveliness subscriber is a `Subscriber` of the kind `LivelinessSubscriber`,
    listed with the session's subscriptions and undeclared as one is, over the id space the engine
    already shares between the two. A session lists its tokens and retracts those that are left at
    close, as it does its listeners. The port asked for nothing: it had the three operations, and
    the crate reaches them through the engine as it does the others. The differential found one
    thing that the engine did not do as upstream does, and it is mended in the engine as an opt-in
    that leaves the pico ABI as it was: upstream's session tells its own liveliness subscribers of
    its own tokens, with the history of a subscriber that asks for it, and its own liveliness get
    finds them, where the engine's plane never delivered a declaration to a subscriber of the
    same session (its link driver is inert, and what it writes is discarded). The registry now
    tells the matching subscriptions inside the declare and the undeclare of a token, on the
    calling thread and with no lock held, replays the tokens a history asks for, and answers the
    get with a leg of its own beside those of the faces. `SessionResources::liveliness_to_self`
    chooses it (since, `CoopConfig::liveliness_to_self`): the zenoh and zenoh-c ABIs tell a
    subscriber each key, and the pico ABI each token, as its header promises of any session's
    tokens, where zenoh-pico's own session tells its peers' alone. The differential has an upstream node declare and
    retract tokens and a node of each side watch them, with and without history, ask for them,
    and declare, retract and drop its own, and compares after each step what every subscriber
    was told and what a get found. The unit tests of the crate had a port picked twice by two
    tests that ran side by side (`LinkFailed` on open); a port is now handed out once by a
    process. 40 of the default lines and 41 and 41 of the other two arms; 9 injected faults,
    none missed.
- **Z5 (landed). Scouting.** `scout` with its builder (`callback`, `callback_mut`, `with`), `Scout`
  with `stop`, the `scouting` module with `Hello` (the wrapper of `wz-zenoh-config`), and the root
  re-export. **Decision: the crate reaches the engine, and the port gains nothing.** A scout is no
  session's: it needs a configuration and a group and nothing a session holds, so it is not an
  operation of `SessionEngine`, and the open does not go through the port either. D1 stands. The
  engine already ran the cadence upstream's `scout` has, for a session that looks for its peers
  (a Scout at once, then the answers to it for a window of a second, the next twice as long, up to
  eight), so that loop is now one drive both use: `ScoutLink::scout_each` hands each Hello to its
  caller as the window gathers it, and the session's autoconnect is a caller of it. What a scout a
  program asks for adds is `ScoutingPlan::for_scout`, which reads the group, the interface and the
  hop limit of a configuration and not whether the configuration enables multicast scouting (that
  is a session's question, as upstream's `scout` does not ask it either), `ScoutLink::bind_for_scout`,
  which does not need the group socket (upstream receives on its per-interface sockets alone, and a
  scout with no socket finds nobody and is no error), and `ScoutStream`, a thread that scouts until
  it is dropped and is joined by the drop, so no callback runs once `stop` has returned. A Hello
  whose role was not asked for is left out, as upstream's receive loop leaves it. One difference is
  recorded and not mended: the Scout the engine sends announces an id, where upstream's `scout`
  announces none, so a node that answers sees the id of a scout it can read and not a scout with
  none. The unit tests find a node of the crate by a scout on a group of their own, check the
  roles, the locators, the windows (the second is twice the first), the stop and the error of an
  unreadable configuration; the differential has a scout of each side hear an upstream node and an
  upstream scout hear a node of each side, with equal transcripts. The surface falls to 2, 115 and
  119 lines of the three arms; 8 injected faults, none missed (one did not compile at first and
  was redone).
- **Z6a (landed). The unstable arm: information.** `info().transports()`, `links()` (also by a
  transport), `locators()`, and the transport and link event listeners with their builders
  (`callback`, `callback_mut`, `with`, `history`, `background`, `transport`), their undeclaration
  (`wait_callbacks`), and the types `Transport`, `Link`, `TransportEvent`, `LinkEvent`.
  **Decision: the engine already reports what the API lists, so the crate reads it and the port
  gains one accessor.** `SessionEngine` had `face_snapshots`, `watch_faces` and `unwatch_faces`
  (the connectivity plane of the C ABI); the crate turns a snapshot into a `Face` (a `Transport`
  and its `Link`s) at the engine boundary, and a listener is one watch of the engine's faces. A
  face that comes up is a `Put` of its transport and then of each link, one that goes down a
  `Delete` of each link and of its transport, as upstream's handlers emit them. `locators()` reads
  what the port now says, `listen_locators`: the locators the listeners actually got, without the
  loopback ones, recorded as they bind (late binds included) and not only for a session that
  gossips. The model of a link gained the common name on the certificate of its peer
  (`LinkSnapshot::cert_common_name`), from which `auth_identifier` is the name of a TLS or QUIC
  link and nothing for the others, the reliable UDP link among them, as upstream's auth ids are.
  A closing session lets go of its listeners before the engine closes: the faces a session
  dialled go down with it and would tell them, where upstream's close drops them first. One
  difference is recorded and not mended: `Link::mtu` is the batch budget the engine negotiated,
  where upstream reports the maximum segment size of the socket of its own end (49152 on the
  accepted end of a loopback connection and 65480 on the dialled one, here), so the differential
  compares its presence and not its value; reporting upstream's number means the link drivers
  compute it, and the budget it would change is the batch size the INIT advertises. The unit tests
  open two nodes and check the lists, the filter by a transport, the history, the order of the
  events, the undeclaration and its wait for the callbacks, the end of a listener's channel with
  its session, a session that closes at either end, a listener that binds late, and the mapping
  from the engine's snapshot (roles, QoS, reliability, priorities, groups, a certificate) with no
  socket; the differential has a node of each side connect to, and be dialled by, an upstream node
  and compares the lists and the events of both. The surface falls to 2, 5 and 8 lines of the
  three arms; 17 injected faults, none missed in the end (three were missed at first: a guard that
  was dead code and was removed, a release before the close that no test closed at the dialled end
  and now one does, and an undeclaration that hung where it should fail).
  The default-feature unit run of the top crate also failed once on an older test, one that
  counts a callback right after the `put` that fired it: a caller-drained session promises that a
  call returns once its callbacks have run, and the drive task drains the same queue, so when it
  took the batch first the caller found the queue empty while the callback was still running. The
  queue now numbers the batches it hands out, `DeferredFireQueue::drain_marked` returns the mark
  of the take that found it empty and `is_settled` says when every batch before the mark has run,
  and the session's `drain_deferred_fires_settled` waits for that, except from a callback (it is
  part of one of the batches, and the others may be parked behind it). The staging calls of a
  `Caller` session use it, and a `DriveTask` session, whose host may hold a lock the drive task's
  callbacks want, drains as before. 4 injected faults, none missed (one hung where it should fail,
  and a test of its own now fails it).
- **Z6b (landed). The unstable arm: timestamps.** Landed: `Session::new_timestamp`,
  `OpenBuilder::with_timestamp_callback`, the instrumentation of puts and deletes, and that of
  gets, queries and replies (`Query::timestamp_stack`).
  **Decision: the engine carries the stack and the session records on it.** The timestamp stack is
  Push extension `0x7`, a ZBuf a node may skip, and wz's engine had no model for it:
  `wz_session_core::ts_stack` now holds its bytes (the format of `zenoh-codec`) and its place in a
  chain, the options of a publication carry the stack it starts with
  (`PublishOptions::with_ts_stack`, one for the loopback leg and one for the Push that leaves,
  because upstream's node records one more interception on a message it routes out), and a
  delivered `Sample` carries the stack it came with and whether it came over a link
  (`Sample::routed`), the fact that makes the node record its routing before it delivers. Who
  records what, and with what clock, is the session's (`TimestampSource`): the bytes of the user's
  callback when the session was opened with one, otherwise a UHLC timestamp off the clock of the
  node, or off one of the session's own. A message read in place is delivered through the owned
  path when it carries a stack, which the lent form has none to add to. All of it is behind the
  session core's feature `pubsub-ts-stack`, which this crate's `unstable` selects: a build without
  it (the C and pico client images) neither compiles the module nor holds the fields, and the
  capability cost gate holds it to that. The differential has a
  node of each side publish, with every combination of the three points and with a callback, to a
  subscriber of the other and to its own, and compares the stacks record by record.

  The query side is the same stack on the other two messages that carry it, as the last extension
  of a Request and of a Response: `QueryOptions::with_ts_stack` gives a get the stack of its
  loopback leg and that of the Request that leaves; a queryable is shown the stack its query
  arrived with (`QueryRef::ts_stack`), which the session completes with its routing, when the
  query came in over a link, and its receive; every reply and error reply a queryable stages
  starts from that stack and records its send, and its routing when the query was a remote one
  (`ReplyOut::with_ts_stack`, then the Response builders); and the reply is handed to the getter
  with the stack of its Response, which the session completes the same way
  (`ReplyView::ts_stack`, with `ReplyStamp` holding it, zero-sized in a build without the feature).
  A Request or a Response read in place that carries a stack is delivered through the owned path,
  as a Push is. The differential has a node of each side ask the queryable of the other and its
  own, with the clock and with a callback, at every combination of points, and for an error
  reply, and compares the stacks record by record. Hiding the timestamp of a reply
  (`HiddenReplyTimestamp`) no longer hides the responder and the quality of service of it.

  A reply is received when it arrives, as upstream records it at the top of `send_response`: an
  instrumented get hands the engine a `ReplyArrival` (`QueryOptions::with_reply_arrival`), which
  the consolidating sink calls on every reply that carries a stack, an error reply and one the
  consolidation then drops included, ahead of what the mode does with it. A `Latest` query so
  records the receive of a reply when it lands, and not when the final lets it go.

  A wz node that forwards a message records its own route, as upstream's dispatcher does for each
  face it hands a Push, a Request or a Response to. The router hat (which a peer of the mesh is,
  since the linkstate forwarder was folded into it) records at its one egress, `egress_to_face`,
  where each destination gets a message and a stamp of its own, and at the multicast group, which
  does not pass it. `NodeHlc::interception_timestamp` is the clock: the node's own, or, for a node
  whose role stamps no data, a clock of its own over the same source and zid, as upstream falls
  back to a lazy HLC; the `trusted-only` policy, which is about data a node passes on as its own,
  does not refuse it. The bytes are the timestamp of a Put (`ts_stack::timestamp_bytes`), which a
  differential holds to upstream's codec in both directions. All of it is behind `pubsub-ts-stack`,
  which `wz-runtime-tokio` forwards to `wz-node-time`.

  A subscriber of the C ABI that is offloaded to a lane is handed no stack, and owes none: the
  stack is a Rust API of upstream's `zenoh` (`zenoh::timestamp_stack`) and zenoh-c does not bind
  it. Measured on the oracle, zenoh-c 1.10.1 built with its unstable API: none of the dynamic
  symbols of `libzenohc.so` is about a stack, an instrumentation or an interception, and its
  timestamp surface is `z_sample_timestamp`, `z_timestamp_new`, `z_timestamp_id` and
  `z_timestamp_ntp64_time`; the headers hold no such name either. There is nothing for the lane
  to carry. The surface falls to 1, 2 and 5
  lines of
  the three arms; 15 faults were injected into the publish side and 24 into the query side, one
  at a time, none missed in the end (the first test of a plain Put could not tell, and one assertion
  was changed so that it can; one fault that deleted a fallback failed to compile and was redone as
  a condition that never holds).
- **Z6c (landed). The unstable arm: the rest.** `Session::config` and `GIT_VERSION`.
  **Decision: the session holds the configuration it was opened with, and the crate names its own
  build.** The session keeps a `Notifier<ExpandedConfig>` made from its `Config` when it opens
  (upstream's runtime holds the same), and `Session::config` hands out a `GenericConfig` over it:
  the reads (`get`, `get_typed`, `get_plugin_config`, the text, the default timeout of a query)
  and the one write the configuration allows a running node, a key of a plugin, which every handle
  of the session sees. `IConfig` is implemented for that notifier in `crate::api::config`, as
  upstream's runtime implements it, so that the trait of the configuration crate is the interface
  and nothing else is exposed. `GIT_VERSION` is `v`, the version of the crate, `-` and a commit, as
  upstream composes it, and a build script (`crates/wz-zenoh/build.rs`) asks `git describe` for the
  commit with the arguments upstream's `git_version!` takes, and says `release` where there is no
  history to ask, so that no crate joins the graph for it. The differential compares what the two
  sessions say of the same configuration, key by key, the error of a key that is not there, the
  typed reads, the writes that are accepted and refused and what a second handle sees, and the
  text of the whole; the version is compared by its shape, since the commit is each crate's own. 4
  faults were injected one at a time, none missed. The surface falls to 0, 0 and 3 lines of the
  three arms: the default and the unstable arms are whole, and what is left is three lines of the
  shared-memory arm (Z7, which closes them).
- **Z7a (landed). The shared-memory arm of the surface.** `Session::get_shm_provider`,
  `zenoh::shm::ShmProviderState` and `OpenBuilder::with_shm_clients`. **Decision: the provider of
  the session is made by the crate from the configuration, as upstream's transport manager makes
  it, and it is not the engine's.** The session reads the `transport/shared_memory` section as it
  opens: shared memory off, or its transport optimisation off, is no provider (`Disabled`); otherwise
  the pool the section names (`transport_optimization/pool_size`) is made on a thread of its own the
  first time the provider is asked for, and the asker is given the receiver of the result
  (`Initializing`), which a later ask turns into the provider (`Ready`) or into an error that stays
  (`Error`), the state machine of upstream's `LazyShmProvider`; the making leaves its outcome in the
  state and tells every asker that waits, where upstream's one word is the first receiver's
  (`docs/upstream-parity.md`, section 7). The state is the enum, `into_option`, `Wait` and
  `IntoFuture` of upstream's, re-exported from `net::runtime`, a hidden module of a module the crate
  does not publish, as upstream does, because rustdoc records a re-export from a hidden module as a
  re-export and inlines an item that is not. `mode` = `init` initialises the subsystem as the
  session opens (`api::shm::init_if_asked`), which is why the engine's refusal of a key it does not
  act on lets that key through when the crate acts on it itself. `with_shm_clients` hands the
  session the storage of clients; **the session negotiates no shared memory with its peers and so
  reads no segment through them, and the storage is kept, unread, for the transport (Z7t)**: an
  accepted option that does nothing, named here and in the doc of the method. The differential
  (`conformance/differential-shm/tests/zenoh_session_shm.rs`) opens an upstream session and a wz
  one with six configurations of the section (the default, a small pool, shared memory off, the
  optimisation off, `init`, a pool no system gives) and compares the state at the first ask, after
  waiting, at a later ask and as a future, what the provider holds and hands out, `into_option` at
  once and a moment later, and a session opened with clients: equal. 7 faults were injected, none
  missed (one that left a variant unused did not compile and was redone twice as a condition that
  never holds). The surface of `zenoh` is whole in all three arms: 709, 965 and 1,025 lines, none
  missing, none extra.
- **Z7t. The shared-memory transport (landed in rounds 3921 and 3922; the upstream `shm` file
  passes 10 of 10).** A payload in shared memory crosses a link, and a multicast group, without a
  copy in both directions, and a large put is promoted into the provider of the session.
  **The process holds two shared-memory systems that share no type**: `zenoh::shm` is
  `wz-zenoh-shm`, the family crate, and the engine's is its own (`wz_runtime_tokio::shm_*`), so a
  buffer is carried and not converted: the engine publishes any chunk a host owns
  (`ShmPublishable`: its own chunk, or a `ShmSendHandle`) and reads a received descriptor with a
  resolver the host supplies (`ShmReader::Host`); this crate wraps the slice of a `ZBytes` as the
  send buffer, takes the receiver's reference as upstream's codec does, and reads a descriptor
  with its own reader into the `ZShm` the application receives. A group that is a
  shared-memory one (`Session::enable_shm`; the stamp is made once, because a group negotiates
  nothing a reconnect could lower) is sent ONE descriptor for every member
  (`publish_shm_on_group`). The promotion is made by this crate before the engine, not at the
  link, and per session and not per peer. **Not a gap:** the extension of a group's Join that
  would announce shared memory (upstream builds its Join with `ext_shm: None`,
  `io/zenoh-transport/src/multicast/link.rs` @ `ext_shm: None,`, and reads a member's as
  `join.ext_shm.is_some()` only for the report of its transports; the descriptor of a group is
  read by any member that holds a reader, announced or not), so a Join that announced it would
  differ from upstream's. The design and the rules by which a buffer falls back to its bytes are
  `docs/shm-transport.md`, whose stages have all landed: a reply in shared memory, from the
  registry and from a node, the `query` and `reply` lists of the optimisation, one shared-memory
  system per process, and the differential over TCP and over a group. An error reply goes as its
  bytes, as upstream's codec writes it, and a differential holds an upstream session and a wz
  session in one process to what two upstream sessions hand each other over TCP.
  **Owed:** a unit test of a group's descriptor in the engine (the upstream file is its
  test).
- **Z8. The graph.** Upstream's tests and examples and `zenoh-ext` built and run against the
  patched graph, on Linux and on Windows. A test that cannot pass is a recorded difference with its
  reason, never a deleted test.
  - **Z8a. The harness and the first measurement (landed).** `scripts/lib/z8_upstream_suite.py`
    provisions the tree of the pin on the host (a shallow clone of the tag, its commit asserted),
    generates a package under `target/z8-suite` that is never committed (upstream's `zenoh/tests`
    copied byte for byte, the helper crate `zenoh-test` beside it, the third-party crates of
    upstream's `zenoh` manifest, every family crate in `[patch.crates-io]`, the top crate by path)
    and compiles and runs each file ON ITS OWN. An exit status grades nothing here (a run that
    selects no test exits 0), so the table carries the number of tests run, and a file that runs
    none is `empty`. Four defects of the harness itself came out first, each making all 33 files
    fail on one line: the helper's `internal` feature wants `zenoh::internal::runtime` (it stays
    off), `shared-memory` has to reach upstream's `zenoh-transport` as well, the crates the tests
    name come from the manifest's dependencies and not only its dev-dependencies, and a value of
    the workspace table can span lines. The first measurement, with `unstable`, `shared-memory`,
    `transport_tcp` and `transport_udp`, ran 33 files:
    - **Pass (10 files):** `atexit`, `attachments`, `bytes`, `connectivity`, `formatters`,
      `handler`, `keyexpr`, `queryable`, `source_info`, `tcp_buffers`.
    - **A router is refused (Z1b), the half of the gate that was recorded as not applying:**
      `acl`, `adminspace`, `liveliness`, `matching`, `namespace`, `qos_overwrite`, `scouting`,
      `timestamp_instrumentation`, `unicity`, and part of `authentication`.
    - **A key the engine does not act on is refused by name (D6):** `qos` (`qos/publication`),
      `qos_overwrite` (`qos/network`), `shm` (`transport_optimization`, Z7t).
    - **Found by the measurement and repaired:** 23 tests of `acl`, `authentication`,
      `interceptors` and `low_pass` stopped on "this configuration cannot be opened
      (DocumentUnreadable)". The document an open hands the plan is the configuration rendered, and
      it states every optional field it does not have as `null` (`id`, `interfaces`,
      `link_protocols`, `flows` of an entry), which the reader, written for an operator's document,
      refuses where it expects a string or a list. The rendering now leaves out a member that is
      `null` and a section that held only such members (`rendered`), and the default it is compared
      with is rendered the same way. `low_pass` passes (4 tests); the others reach their router.
    - **Open, with the reason known:** `session` and `unicity` call `tokio::task::block_in_place`
      and `Handle::current().block_on(..)` from inside a callback, which presumes the callback runs
      on a worker of a multi-thread runtime, as upstream's do. Here a callback runs on the thread of
      the face, a current-thread runtime over state that is not `Send`, where `block_in_place` is
      refused and a blocking call that waits for the face would wait for the thread it is on. The
      decision is where a callback runs: inline, as now, or on a dispatcher of its own with an
      ordered queue per entity, which lets a callback block and re-enter the session at the price of
      a hop per sample and a bound to choose. It is not made here.
    - **Read again after the repairs of rounds 3866 to 3873:** `interceptors` (7 of 7),
      `connection_retry` (6 of 6), `callback_drop_on_undeclare` (14 of 14), `cancellation` (4 of
      4) and `events` pass. `namespace` passes 8 of 12 and `liveliness` runs 46 with every test
      that opens no router passing; what each of them lacked is in the ledger (a repeated id of
      the interceptors, the session's wait for the callbacks of every entity and the end of a get
      that nobody answers, the session's own admin space, a liveliness key told once however many
      tokens sit on it, and the namespace of the answer to an interest).
    - **The router session (an owned slice, not a half-gate).** The refusal of `mode` = "router"
      stays, and 15 files wait on it (`liveliness` 39 tests, `namespace` 4, `acl`, `adminspace`,
      `matching`, `qos_overwrite`, `scouting`, `timestamp_instrumentation`, `unicity`, part of
      `authentication`, `routing`). The data plane exists (`RouterForwarder`, with a Local face
      that hosts a node's own declarations, `docs/peer-region-hats.md` section 12), and its
      bootstrap lives in the demo binary (`crates/wz-ap-demo/src/runner.rs`,
      `run_router_hat_until`, about 1,800 lines) over the library's `peer_loop`
      (`crates/wz-runtime-tokio/src/accept_loop.rs`). The way in is an `Engine::Router` arm
      whose node thread composes what `wz-capi-core` already builds privately (the bind, the
      accept and dial configurations, the init parameters, the scouting responder) with a
      `RouterForwarder` and `peer_loop`, in a module of its own. The order, each step landing whole
      and judged by an upstream file: (1) the arm with its thread, responder, zid, close, listen
      locators and peer list, every other method refusing by name, which opens the tests that
      use a router only as a broker (`scouting`, the routed variants of `namespace`,
      `timestamp_instrumentation` and `unicity`, and the client and peer variants of
      `liveliness`); (2) an id-keyed hosted subscriber and queryable, publish and the node's
      timestamp; (3) liveliness from the Local face (no door exists: a token, a hosted
      liveliness subscriber and a liveliness query); (4) a get from the Local face (no door:
      `route_request` is keyed by an inbound face) and the matching status; (5) the access
      control, the authentication and the admin host, which the demo carries and must be
      extracted. Three risks are recorded: the origination doors of steps 3 and 4 are new routing
      code, a hosted callback runs under the read guard of the tables (a declaration made from it
      deadlocks, and `session` and `unicity` already block inside callbacks), and the hosted
      queryable cannot hold a reply or read a payload.
    - **A peer that accepts sessions is the router node at node mode Peer (rounds of 2026-10-30).**
      Upstream's peer routes between the sessions it holds (its peer hat, and a broker hat for the
      clients south of it), which the registry of faces does not: a client that dials a peer
      and a token behind the router that peer dials were two faces nobody joined (the six
      `clientviapeer` tests of `liveliness`). `OpenPlan::peer_fits_node` says when a peer is a
      node: it listens, joins no multicast group, scouts to dial nothing, and binds its listeners
      at the open (`listen/exit_on_failure`); any other peer stays on the registry. The node
      runs `RouterForwarder::for_node` at node mode Peer, advertises its locators, and dials the
      nodes its gossip admits (`enable_autoconnect`). Measured with it, `liveliness` is 45 of
      46 and runs in 220 s where it took 676 s. What the node had to carry for a peer, found by
      the upstream files and by this crate's own unit tests: all that a message says is shown to
      the subscriber and the queryable of the node's session (`sample_of_push`,
      `RequestQueryView`), where it was handed a key and a payload; the node records its routing
      on the stack of an instrumented message, query and reply (`timestamp_instrumentation`
      48 of 48); a subscriber or queryable the node hosts is pushed to the faces that asked for
      it and withdrawn from them; the node's session reads a descriptor into its own buffer and
      publishes a chunk of shared memory (`shm` 10 of 10), asks with a chunk as the value of a get
      (its descriptor to a face that negotiated shared memory, its bytes to any other,
      `RouterState::get_numbered_shm`), and reads a descriptor for its own subscribers and
      queryables with the reader the program opened it over or the default POSIX reader (a query
      job carries the view read while the route held the chunk); a get of the node's session has a
      deadline and ends with the `Timeout` reply; a watch is answered after its first verdict;
      and the face thread runs inside a current-thread runtime, which is how the callbacks of
      the top crate know to queue the items they are handed. **A defect the unit tests found in
      the registry itself:** a peer that received several tokens a node declared by their
      keyexpr (the id `0` of each) kept the first and refused the rest as a repeat; each keyexpr
      is now a token of its own. **Owed:** a listener bound after the open, a multicast group
      and a scouting that dials, on a node for a peer (each keeps the peer on the registry);
      `regression_3` (the router does not broker the token of one peer to another peer, and
      the locators that would make them dial each other are not gossiped to peers); a key
      declared by an id (the node names none, which is only an optimisation of the wire);
      the unit tests of this crate open the registry unless a test says `with_the_node`.
    - **`routing` with peers on the node: 6 of 8.** `gossip`, `gossip_regression_3`,
      `router_linkstate`, `scouting_delay_regression`, `three_node_combination` and
      `two_node_combination` pass. The open of a node that is a peer returns once an endpoint it
      connects to is up (within its start window) and at once when it connects to none, where a
      router node's open is held for `scouting/delay` in full: the held open was the 500 ms
      `scouting_delay_regression` measures. `gossip_regression_1` and `gossip_regression_2` fail
      because the linkstate view of a peer node carries a peer two links away although
      `scouting/gossip/multihop` is off; that is the side of the node's peer net and its admin
      reply, and it is the next item.
    - **`regions` (measured 2026-10-30; the harness now gives the file `internal`, whose `cfg`
      compiled all of its tests out): 126 tests, 6 pass.** It is the 1.10 regions feature: a node
      names its region (`region_name`, carried in the INIT extension), a gateway keeps the
      subregions of its south apart (`gateway/south` with filters on modes, interfaces, zids and
      region names), and a client with a multicast group is the gateway of the peers on that
      group. Each scenario runs five kinds of test in several start orders (`putsub`, `getque`,
      `toksub`, `pubsub`, `queque`). What fails, with its reason: (1) 66 tests refused
      `region_name` (the key was read by the config but acted on by nobody:
      `SessionLinkActions::set_local_region` had no caller outside the demo); the key is
      honoured now, through the offer of each session of the node (`SessionOffer::region`), and
      the count of tests that pass moved from 6 to 10 (the scenario 4 and 5 ones that observe
      only delivery); (2) the delivery tests of scenarios 1, 2 and 3 end with a timeout
      (`gateway/south` reaches the hats of a node only through the demo's flags, and a client or
      a peer that holds a multicast group, dials what it scouts and keeps a subregion apart is
      not a node of the API yet: such a peer stays on the registry); (3) the `pubsub` and
      `queque` kinds, about 50 tests, also count events: they assert how many times a node's
      north hat registered a subscriber or a queryable, read from tracing spans named
      `demux{zid}` and `register_subscriber{self, res}` of upstream's routing code. That is a
      count of upstream's steps, not an observable of the API, and the peers of those tests are
      registry peers, which have no hat to register in; it can be met only by a routing that
      opens the same spans, which is a decision of its own and is not made here. Slices, in
      order: the gateway partition on the nodes of the API (the router node and the peer node
      take `gateway/south`, with the region names of the remote's Init), the peer that holds a
      multicast group and dials what it scouts as a node, the client that holds a group, then
      the spans. The spans were met (rounds 4029 to 4032) and the peer that scouts is a node
      when it keeps a south apart: scenario 2 passes whole, and so does scenario 1 now: a
      client that listens, is told its router and keeps a south apart is a node that forwards
      between the router and the peers that find it, and all 126 pass (measured twice on
      2026-11-02, a process per test; 124 passed in the run before the link admission repairs).
      Three things were missing for the client node, each found by the tests: a router keeps
      what a client declares by the id the client numbered it with, and a node that sent every
      declaration as id 0 had each replace the last, so the node numbers them for the face
      (one id for each key; a south peer is numbered the same for its tokens, which reach it
      in the flood and again in an answer); a client is told only what it asked, so the
      interest of a peer south of the node is brokered north, and sent again to a router that
      comes up after it; and a token the node learned as an answer was relayed and not held,
      so its withdrawal reached no one. The client node ran on the tables of the peer node
      then; its north is the pin's client hat now, at node mode Client
      (`docs/peer-region-hats.md`, section 15). A south kept
      apart is placed by a node alone, so an open that would keep one and fits no node (a
      client that is told no router, a C ABI or a build without `router-node`) is refused by
      the key
      (`OpenRefusal::GatewayNotCarried`, decided once in `OpenPlan::carries_south`) and not
      opened as the registry of faces, which has no south to partition. The 126 tests pass
      with the refusal in place, so none of them states a partition in such a shape. The
      refusal falls away shape by shape as the node takes the shape: the first it took is the
      peer that accepts no session, which dials the remotes it places in its south (a node
      between two listeners it dials into two subregions carries a put from one to the other;
      the same test with the open as the registry of faces fails, gossip off on all three).
      The second is the client that accepts no session and is told its router: it dials the
      router and a peer it places in its south, and a put from the peer reaches a subscriber on
      the router through it (with the fit and the refusal both removed, the put does not cross).
      A client that is told no router scouts for one, which no node carries, and is still refused.
      The C ABI holds a node as well, in a build with its own `router-node` feature (on by
      default, as a router is in zenoh-c's own build): the handle of a session is a `SessionHandle`, the registry of
      faces or the node, and the open takes the node where `OpenPlan::node_for_south` says so.
      The operations of that ABI are written over the registry, and a node answers the ones it
      carries (its id, closing, put, delete, the subscriber, the publisher, get, the queryable,
      the querier, liveliness, the matching of a publisher and a querier, the stamp of a
      timestamp and a declared key) and `Z_EUNAVAILABLE` to the rest, which a handle that is
      not there (`Z_ENULL`) is not mistaken for. The operations come over to the node one
      family at a time: put, delete, the subscriber, the publisher, get, the queryable, the
      querier, liveliness and matching are carried (a put whose payload is a chunk of shared
      memory goes out as the chunk, its descriptor to a face that negotiated shared memory;
      the value of a get goes out as bytes; and a get is ended by its cancellation token,
      which ends the one query the node's face holds for it), then the two that need only
      the session's id: a timestamp is the node's id and the wall clock, and a declared key
      is the key it names, with no alias bound (a node names every key whole on the wire, so
      its undeclaration has none to retract), then what the faces of the node say: the peers
      and routers it is linked to, its transports and links, and the listeners that hear of
      one coming and going, read off the node's own face table through the one `FaceSource`
      the registry shares (`SessionHandle::face_source`), then the resource snapshot (the
      messages the node's faces received, read through `RouterMessagesView`, which sums the
      faces that are up with the ledger of the ones that have gone, as the registry's own
      count does), and a group is carried: the
      membership rules the runtime's group runs (the keys, the ids refused, the table of leases
      and what an event does to it) are `wz_session_core::group_view`'s and shared by both hosts,
      and a node joins ONE copy of the group over its engine (`NodeGroup`, where the registry
      joins one for each face), into the same aggregate the C program reads, with its beacon and
      watchdog the node's own periodic jobs and a member heard of by its beacon alone asked for its
      record by a query of the node's own face (and read by upstream's own group, the pinned
      `z_view_size` dialing the node as a client: it finds the node by its keep-alive and record
      and by its announcement, the node drops it on the lease it stated, and a wz client and it
      meet through the node, `router_node_zenoh_ext_group_interop`); and the advanced
      subscriber is carried: its host is written over the port's engine, and a node is one
      (`RouterState` implements `SessionEngine`, so that the subscriber is hosted on the data
      plane, its liveliness on the node's own face (a liveliness get through the port is answered
      there too, from the tokens of the router's tables and the node's own, in one leg that has
      ended when the get returns, as the C door's snapshot is), its history and recovery are queries of
      that face and its periodic jobs run on the node's own `PeriodicJob`, the one the
      advanced publisher's heartbeat runs on); and the advanced publisher is carried: the composite is the registry's own
      (`AdvancedPublisherOn`), hosted on a node by `NodePlane`, whose cache queryable is hosted
      on the node's data plane, whose `@adv` token is the node's own liveliness token, whose
      puts are the node's publications under the node's one clock (`RouterForwarder::node_hlc`,
      so a node that does not stamp refuses a cache with no miss detection, as upstream's does),
      and whose matching reads the node's tables beside the interest the publisher declared;
      and the node has the shared-memory provider of its own that the registry has
      (`RouterState` carries the one-shot extension slot a session has, and
      `z_obtain_shm_provider` reads it through `SessionHandle::shm`; with shared memory off
      it answers disabled). In a build with `router-node` a router opened through the C ABI is the
      router data plane whatever it holds (`OpenPlan::node_role`), as the Rust API's is, and
      forwards between the clients that dial it; a peer or a client is a node there only where
      it keeps a south apart, and a build without `router-node` opens the registry of faces,
      which forwards nothing, for every role. `router-node` is a capability of
      `deploy/wz-config.toml` (the C ABI and the core export it): on in zenoh's and zenoh-c's
      own default builds (`configs/zenoh_defconfig`, `configs/zenoh-c_defconfig`) and on in
      the C ABI's default build, which is the zenoh-c preset, so a drop-in built by default is
      a router that forwards between its clients (until 2026-11-05 it was off there, and a
      drop-in built by default was a router that forwarded nothing: `upstream_on` set against
      `default = "off"` stated that as the gap, and the default's removal pays it). The node
      is 1,285,904 bytes of text (13.3 percent) of the default build, read by
      `capic-default` against `capic-default-lean`, the default without it, in the cost gate.
      A profile that is a client states it off (`host-client-tcp-query`), since it implies the
      peer role and the query and liveliness planes, and a build that leaves it out says so.
    - **Open:** `routing` (the two above) and `open_time` (its tests are ignored upstream).
    - **The hosted lane (Layer Z8, in `nightly.yml`: the job `z8-upstream`, a matrix of six
      shards of the tests' rows, and the job `z8-examples`, the examples bridge's scenarios) and
      the table it holds the report to.** Layer Z8c is the same shards on the cooperative engine
      (the job `z8c-upstream`), held to `docs/z8-expected-coop.tsv`
      (`docs/design/router-on-coop-engine.md`, R9). `docs/z8-expected.tsv` names, for each file of upstream's `zenoh/tests`, the outcome
      it has, the fewest tests that pass and whether the lane runs it; `scripts/lib/z8_expectation_gate.py`
      compares the report of the harness with it. A file below its row fails the lane, a file
      above it is a line to raise. The first measurement with the table caught a regression in
      `liveliness` (44 of 46, then 43) that no other gate saw: a node peer's open returned when
      its first link was up, before the nodes it dialled had told it what they hold, so a
      subscriber declared right after the open was told of tokens that were already alive;
      the open now waits for one connected and ingested node for each endpoint it dials, as
      upstream's start conditions count one connector for each. The `regions` file is in the
      lane since it passes whole (126 tests, each in a process of its own, ten minutes on a
      build host of thirty-two cores, so the harness allows it 1,800 seconds); whether the
      hosted runner meets its multicast groups is read from its first run. The harness raises
      the open files limit of its runs: a dozen sessions of one process pass a shell's 1,024.
    - **The arm with `internal` (2026-11-07):** `keyexpr`, `atexit`, `session` and `regions` run
      with the feature (`FILE_FEATURES`), which also turns on the helper's own `internal`. The
      close that runs in the background (`CloseBuilder::in_background`, `NolocalJoinHandle`) is
      upstream's. `zenoh::internal::runtime::{Runtime, RuntimeBuilder}` and `zenoh::session::init`
      are a started node that sessions share (the module `runtime` of the crate): the engine is held by an `Arc`
      (`RuntimeCore`), a session made by `init` has entities, callbacks and a closed flag of its
      own and does not close the node, and `Runtime::close` closes the node and so every session
      on it. `session` is 9 of 9 (5 before). The two lists of aggregated keys of upstream's `init`
      builder are not here: nothing in the crate reads them.
    - **Windows (2026-11-08):** the suite, run on the Windows host at the head of the main line
      (33 files, the tree came with the rust backends of the code generator and a disk of
      46 GB free; a build directory of 26 GB fills a smaller one): 31 files hold their row, with
      `keyexpr` 16, `atexit` 4 and `session` 8. `session` loses 1 of 9 and `shm` 2 of 10 to a link
      that cannot open (`LinkFailed`), the failure the first Windows run traced to the group
      address 224.0.0.1, which the system refuses to join (the same refusal for stock zenoh). `regions` was 125 of 126 once, and 210 of 213 in a run of its scenario 5 queryable
      test alone; Linux ran that test 250 times and the whole file three times without a loss.
      The three losses are one cause, read from the kept log of the first: a fifth router
      dials its five endpoints in turn (upstream dials in turn too), its declaration reaches the
      fourth before that router has been told of the fifth link, the fourth forwards it down the
      tree to the fifth as to a child, and the fifth, which also had it from the sender, counts a
      registration that changes nothing (`return=false`). Upstream's router hat forwards to the
      children of the source's tree by the same rule (`send_sourced_queryable_to_net_children`
      in the pin's router hat), so this is the race of that design, held open by the slower
      scheduling of the host; wz changes nothing for it, and a test that counts registrations
      is exposed to it at about 1.4% on Windows.
    - **The budget of the lane (2026-11-08):** four hosted runs with a verdict took 34 to 36.5
      minutes (three green; the fourth lost one test of `regions`, a registration that a late peer
      of the scenario 7 group did not count, and ran to the end), so the job's ceiling is 60 minutes and it carries the margin gate of the
      other jobs (alarm at 90%, floor at 20%). It was 150 minutes with no gate.
  - **Z8b. The ecosystem crate and the examples (harness written, not measured).** The other two
    thirds of the gate. `zenoh-ext` is not a member of the family: it is the crate the family must
    meet, so the harness copies its source at the pin into a workspace of its own beside the suite
    (`zenoh-ext-suite`, sharing the suite's build directory), resolves its manifest's workspace
    inheritance to the registry and patches the family in, and runs its library's unit tests with
    and without its unstable half (`zenoh-ext.lib`, `zenoh-ext.lib-stable`) and its two test files,
    as rows of the suite's report and of `docs/z8-expected.tsv`. A workspace of its own, because a
    crate that does not resolve against the family must not stop the files of `zenoh/tests`.
    The examples are run by `z8_upstream_suite.py examples-run`: upstream's examples package is
    generated twice, over upstream's crates (the control) and with the family patched in, every one
    of its 31 programs declared and compiled on its own, and `zenoh-ext` made optional behind a
    feature that the three programs naming it require, so that crate's compile hides none of the
    other 28. The ecosystem crate's own examples package (`zenoh-ext/examples`: the advanced
    publisher and subscriber, and two programs of the group), which takes the first package's
    arguments, is a member of the same generated workspace, so its 4 programs are built in the same
    graph. `docs/z8-examples-expected.tsv` declares 31 scenarios that together run all 35 (a
    subscriber and the put, delete or publisher it hears, a queryable and the get or querier it
    answers, a storage between a put and a get, a forward, a pull, the three liveliness programs,
    ping and pong, the two throughput pairs, info, scout, the programs that run alone, the advanced
    publisher and subscriber, and two groups), each with
    what it must show: a count of the lines that hold a text, or how a program ended. A scenario is
    `same` when the family's run shows what the control's does, line shapes and endings included;
    `z8_expectation_gate.py --check-examples` grades the report, and a control that does not show its
    row fails the row. Every new row is `unmeasured`, a status that turns a measurement into a note
    and never into a failure; the rows of the ecosystem crate are in the hosted lane, the scenarios
    are not until a build host has measured both arms once. **What `zenoh-ext`'s unstable half
    names of the family, read from its source; each is built, and a compiler has yet to say
    whether anything else is owed:** the helpers `internal` re-exports from the family's own crates
    (`bail`, `zerror`, `zlock`, `zread`, `zwrite`, `zasynclock`, `ztimeout`, `ResolveFuture`,
    `ErrNo`) and `internal::runtime::ZRuntime`; `TaskController` and `TerminatableTask`, of the
    member `zenoh-task`; `Condition`, of the member `zenoh-sync`, which is whole because upstream's
    transport and links, built over the patched graph in the suite, take its event, mvar, signal and
    object pool; the `KE_*` chunks of the admin space at the crate's root with `internal`, as
    upstream's cfg states them (`api::admin_keys`, apart from the admin module that only `unstable`
    compiles); `Session::downgrade` public with `internal`; a `WeakSession` that holds a `Session`
    it never drops as one and dereferences to it, upstream's ownership; and `Session::hlc`, below.
  - **`internal`: the one difference from upstream's surface, the type of the clock a session
    lends.** Upstream's `Session::hlc` returns `Option<&uhlc::HLC>`, the runtime's clock. The node's
    clock here is not a `uhlc::HLC`: the engine keeps `uhlc`'s arithmetic in one atomic word
    (`wz_session_core::hlc`, held to `uhlc` by a differential test over random clock traces), which
    stamps from four threads in 29 ns where `uhlc`'s lock costs 52 ns, and a refused remote stamp in
    13 ns where `uhlc` formats a message in 78 ns (the measurements of `wz-node-time`'s
    `node_clock`). A `uhlc::HLC` cannot be laid over that clock: its physical clock is a `fn` with
    no state and its last stamp sits behind its own lock, so a `uhlc::HLC` beside the node's clock
    would be a second clock of one identity with a last stamp of its own, the defect `node_clock`
    was written to remove (two clocks of one `uhlc::ID` break the uniqueness of the stamps both
    make). The session therefore lends the node's own clock as `zenoh::internal::NodeHlc`, with every
    public method of `uhlc::HLC` 0.8.2 under the same signature and the same meaning
    (`new_timestamp`, `get_id`, `get_delta`, `update_with_timestamp`; `Default`, which makes a
    clock of its own, has no counterpart, since this clock is the node's). Its stamps, its refusals
    and its bound are held to `uhlc::HLC` over the same traces (`wz-node-time`'s
    `the_node_clock_lent_as_uhlc`), and a unit test of `zenoh` holds that the lent clock and
    `Session::new_timestamp` are one clock. The text of a refusal names the remote stamp and the
    bound, not the reading `uhlc`'s also prints, which the engine's clock does not hand out. What
    remains different is the type's name and path; the surface gate does not read the `internal`
    arm (its arms are the default, `unstable` and `unstable` with `shared-memory`), so there is no
    data of it to declare the difference in, and this paragraph is where it is declared. A node of
    any kind lends its clock: the registry of faces the one it holds (`SharedSession::node_hlc`),
    the router data plane, which a router and a peer that accepts sessions are, the one it stamps
    with (`RouterState::node_hlc`, by the role and `timestamping/enabled`, so a router lends one by
    default, as upstream's router has an HLC by default), and `Session::new_timestamp` reads the
    same clock on either. The `clock-quality-stamping` policy (`trusted-only`) is applied where the
    node stamps data it passes on and not in the clock, because that is where upstream decides:
    `uhlc`'s `HLC::new_timestamp` always gives a time, and each stamper chooses whether to take
    one (`treat_timestamp!` in the dispatcher for what it forwards, `resolve_put` for a publication
    of the session, `Session::new_timestamp` for a program that asks). So `NodeHlc::stamp`, which
    the forward path, the publication of the session, the reply and the caches take, holds the
    policy, and `NodeHlc::clock_stamp` and the lent clock, which a program reads for itself, do
    not; until this was settled `Session::new_timestamp` of a `trusted-only` node answered the wall
    clock where the clock it lends answered the node's time. The two C ABIs follow the same rule:
    zenoh-c's `z_timestamp_new` gives the session's node clock and the system time where the node
    holds none, as upstream's `session.new_timestamp()` does (`wz_capi_c` revision 16), and
    zenoh-pico's gives the registered clock's time whatever its standing (`capi-pico` revision 2).
    zenoh-pico's reads the wall clock where nothing is registered, and passes either reading
    through the session's last time given, as pico keeps `_last_timestamp` in its session: one
    session's stamps strictly increase whichever clock they come from, a clock registered or
    removed while the session is open included, and run out only past the greatest time there is
    (`Z_ERR_TIMESTAMP_GENERATION_FAILED`). The session's advanced publisher stamps through the
    same last time given (the plane's `AdvancedPublisherPlane::order_stamp`), as pico's stamps
    each sample with `z_timestamp_new`, and the session's node clock learns every time given
    (`NodeHlc::absorb_word`): a program's stamps and the samples' are one order, and the node
    clock's own proposal is that order wherever it could learn the time before it. The other
    planes (the runtime's, zenoh-c's) carry the node clock's proposal as it is. A sample that
    cannot be given a time is refused on every plane and nothing is sent: a pico session with
    no time left (`PublishError::TimestampExhausted`), and a `trusted-only` node whose clock is
    not trusted (`PublishError::ClockUntrusted`); pico's doors answer both with
    `Z_ERR_TIMESTAMP_GENERATION_FAILED`, as pico's put answers a failed `z_timestamp_new`.
- **Owned slices for the configuration-driven features** named in D6 (acl, authentication, low
  pass, downsampling, qos overwrite, namespace, admin space, connection retry, tcp buffers): each is
  a slice or an explicit, recorded refusal; none is implicit in Z1.

## 7. The proof, by layer

1. **Surface.** `scripts/lib/rust_api_surface.py` per arm; the ratchet falls from 709, 965 and
   1,025 to 0.
2. **Differential tests (`conformance/differential`).** The data modules as the lower crates are.
   For behaviour, the same program runs against upstream's `zenoh` and the wz crate side by side
   in the one test process and a transcript of what each saw is compared, including the text of
   each error. Two-node programs run three ways: upstream with upstream, wz with wz, and upstream
   with wz over TCP and over multicast, so the wire is held as well as the API.
3. **Upstream's own tests and examples against the patched graph** (Z8).
4. **Injected faults** over each slice's tests, as the lower slices were.
5. **Size.** A size-gate case from Z1 for the API layer over each engine, measured against
   upstream's `zenoh` built with the same switches (the baseline is named here because the
   cooperative engine's earlier measurements were against pico, which is not this crate's
   comparison).

## 8. What is open

- **O1. The port's gaps are per path and are measured by the spike (section 5), not listed here.**
- **O2. Error wording.** Upstream's errors are boxed text. How much of the wording a consumer
  depends on is answered by Z8; until then each difference is a D7 class.
- **O3. Whether the top crate ever names both engines in one build.** D5 chooses one per build;
  a program that wants both would be two processes.
- **O4. The pin moved to 1.10.2 (round 3976), and what that release changed that wz does not
  carry yet.** The family follows upstream's version, so `zenoh`, `zenoh-c` and the reference
  train are 1.10.2 (zenoh-pico followed in round R3987, see the end of this bullet). Measured by diffing the two
  releases' trees: the public Rust API grew by two lines, `Hello::locators_iter` and the unstable
  `Link::interfaces_iter`, both ported with their tests; the C API changed one declaration (the
  `_options` of `z_open` lost its `const`), which wz's `z_open` accepts as it is; no
  configuration key moved. Upstream's own suite measured at 1.10.2: `shm` 10 of 10,
  `liveliness` 46 of 46, and the new `interest_undeclare` 1 of 1. Carried, each read in the
  1.10.2 source and none built: (a) the QUIC control stream is opened when the first frame is
  written and not at the open (the wire is the same, which is what was measured, and wz opens
  it at once; the item changes no byte a peer reads, so wz is left as it is); (b) a multicast
  group honours `transport/multicast/compression/enabled` (taken: a compressing group's
  datagrams are batches, the one-byte `BatchHeader` in front and the payload lz4-compressed when
  that is smaller, the JOIN beacon and each fragment of a chain included, as the unicast
  session's are; `MulticastParams::compression`, `frame_budget` takes the header from the
  batch a frame may fill, `enqueue_wire` on the way out and `unwrap_batch` on the way in. Multicast
  has no handshake to switch it on, so a group's members state the same, and a build without
  `transport_compression` refuses the open of a node that joins a group with the key set,
  `OpenRefusal::MulticastCompressionNotInBuild`; the profile with no allocator does not compress.
  The key is read by the C ABI session and its router node, `C_ABI_SESSION_HONOURED_KEYS`, and
  the demo's groups state no such switch. Measured over a real UDP group by
  `compressing_group_delivers_a_compressed_publish`, and against a stock zenohd built at 1.10.2
  by `zenoh_multicast_compression_foreign_witness`: what that zenohd beacons on a compressing
  group is a batch wz unwraps and, without the key, the bare JOIN; a compressing wz member is
  listed in its admin space, a member that disagrees about the wrap is not, and a plain member
  of a plain group is, as the control. What the first runs showed and nothing explained, the
  listing losing the group's locator after a mismatched member's datagram, is zenohd's: its
  receive task of a multicast link returns the error of a datagram that does not decode and the
  transport is deleted, so one such datagram from any member takes the group down for that
  zenohd; wz's receiver drops the datagram and goes on, and is not to follow); (c) a
  companion link of a mixed-reliability pair takes the transport's batch size as its limit
  (measured in round R4015: wz has no such pair, its QUIC offers neither the mixed-reliability
  nor the multi-stream protocols, `quic_plaintext.rs`, so the item has no subject until the link
  has one; the datagram link's own budget already enters `negotiated_batch_mtu`); (d)
  the shared-memory negotiation refuses the link when an offer cannot be honoured, where 1.10.1
  ran without it (taken in round R4015: an acceptor's challenge mismatch, a malformed OpenSyn
  and counters that cannot be opened refuse the link, an initiator reads the OpenAck against
  the offer in the InitAck, an unmappable segment refuses it, and a malformed InitSyn is
  ignored, which 1.10.x has done since the `bail!` of 1.5.0 went; `ShmAuthError`. A stock zenohd
  cannot be made to provoke these refusals: it commits only at the OpenSyn and the OpenAck, after
  both ends have opened each other's segment, and a segment that cannot be opened at the InitSyn
  or the InitAck is traced and the step goes on plain, so they stay held by the tests of
  `extshm.rs`. What a zenohd at 1.10.2 does show is that lenient half: a wz dialler in a mount
  namespace with no `/dev/shm` in common with it, and the zenohd, both go on without shared
  memory and the session establishes, where the same dial with the host's `/dev/shm` negotiates,
  `wz_dialler_that_shares_no_dev_shm_establishes_with_a_zenohd_without_shm` and its control); (e) an
  unresponsive peer's pipelines are disabled at once and its transport is
  deleted and not closed with a frame (taken: the first half in round R4015, a session a
  congestion close was ordered of refuses every later send at once, `congestion_close_ordered`;
  the second in the round after, the statechart's `tx.congestion.exhaust` arm goes to `Closed`
  and not through `Closing`, so no Close frame is written and the link is released, where it
  had sent one with reason UNRESPONSIVE; the action `set_close_reason_unresponsive` went with
  it, and `close_for_capacity` and `close_for_replacement`, which send their own Close first
  and then ask for this close, no longer send a second one behind it); (f) a newer link state restates the role of its node
  (`crates/wz-routing-graph/src/lib.rs` fills it only while unknown), and an interest that goes
  away clears the finalised flags of its face (both taken in round R4006: a newer link state
  now restates the role of its node whether or not it was known, and an end of interest takes
  the flags its `DeclareFinal` set off the gateway); (g) the start conditions of a peer are released
  by a synchronous call (measured in round R4015: an internal change of upstream's, a sync mutex
  in place of an async one so that a connector task cannot deadlock the session under the
  router's lock; wz has no `StartConditions` or `wait_declares`, so there is nothing to carry).
  Taken in the same round: the key `segmentation_offload` of a QUIC
  locator, and the dropping of multicast addresses from a `tcp` or `tls` name. Round R3987 moved
  the zenoh-pico submodule to 1.10.2 and FreeRTOS-Kernel to V11.3.3 (which upstream published in
  between). Measured: the pico CLI oracles build from the new tree (its CMake now includes
  `cmake/feature_config.cmake`, where the switch definitions moved, and
  `scripts/lib/upstream_switch_map.py` reads both files; 49 switches before and after), the arm
  headers agree with the defconfig, the pico drop-in programs on the tokio engine and the
  `--ignored` demo sweep pass, and the Zephyr comparison image builds in both arms once its
  Kconfig states the switches pico's own defaults had on (the module's Kconfig has no default
  for a switch, so an unstated one is off, which dropped `z_encoding_application_json`). FreeRTOS
  V11.3.3 built on `thumbv7m` and booted on `mps2-an385` (session established). (h) carried from
  the pico release: 1.10.2 refuses a timestamp whose ZID length is over 16 when it decodes one
  (#1345), and so does zenoh; the wz decode of the `Timestamp` codec as a view slices `zid_len`
  bytes without that bound (`out/wz-codecs/timestamp.rs`, generated from `sce:max-size="16"` in
  `sources/codecs/timestamp.scxml`, which the view decode does not enforce), and the sample
  projection then truncates to 16 (`crates/wz-session-core/src/sample.rs`). Read in the
  generated code, not run; the repair is in the generator's decode of a bounded length-ref
  field, which is the SCE owner's. Reported to the SCE session and answered (2026-11-01): the
  decode is meant to refuse (the largest encoded size of a codec is computed from
  `sce:max-size`, so a decode that accepts more breaks it), the generator is wrong and the doc
  comment is right; only the C11 arm of the generator's length-ref decode compares the length
  with the bound, and the Rust, C++, Kotlin, Go and Python arms and the string variant do not
  (the same gap holds for `sce:max-count` on the heap-backed repeat decode, and on the encode
  side). The fix is made in the SCE generator and wz regenerates `out/**` when it lands; wz adds
  no check of its own in a wrapper and does not change the generated documentation. Closed by
  the generator: SCE 3ee3508e44 (a codec length or count past its bound is refused on every
  backend, ADR 0077 step 1) is behind the pin since the SCE crossing of round R4167, and the
  generated decode of a bounded length-ref, bytes or text, compares the length with the bound
  before it reads a byte (`out/wz-codecs/timestamp.rs`, `out/wz-codecs/locator.rs`). Held in
  two places: `crates/wz-codecs/tests/it/files/declared_bounds.rs` refuses an identity of 17
  bytes and a locator of 256 as `LengthOutOfRange` in the lent form, the node's and the heap's,
  with the frames at the bound as the control (only the node answers its capacity for a
  locator of 255, after reading it whole); and
  `conformance/differential/tests/zenoh_push_put_chain.rs` takes a Push of a Put upstream
  wrote with an identity of 16 bytes, which both read alike, makes the identity 17 bytes, and
  both refuse it. The truncation in the sample projection is no longer reachable from a
  frame. The same test holds the other half of ADR 0077 section 7 to upstream: a Put whose
  extension chain is longer than a node stores inline (9 and 32 extensions; 8 is the control)
  is read by a participant with an allocator entry for entry as upstream reads it. Its
  receive path lends a Push at the node's capacity and hands one past it over owned, read at
  the heap's, where it refused it before; the profile with no allocator still refuses it, as
  its capacity says.
