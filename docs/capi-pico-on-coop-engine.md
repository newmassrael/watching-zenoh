# The zenoh-pico C ABI over the cooperative engine

Status: in progress, 2026-12-13.

What is decided, what each step built and measured, and what is still open for
step 3 of the size structure (steps 1 and 2: the size gate builds its own pico,
and one TCP stream link for the cooperative runtime). Decisions follow the
standing criterion of this tree (the long-term correct design, cost not
counted); the reason for each is next to it. Section 2 is the state the work
started from: the pico ABI now runs on the cooperative engine alone
(`docs/design/tokio-engine-exit.md`, T2e).

## 1. The question

The library a zenoh-pico program links in place of zenoh-pico is several times
pico's size when both are built with the same switches. The question is what
shape the C ABI takes so that its size is the size of what it does, and so that
it behaves as pico behaves in both of pico's threading arms.

## 2. What is built, and what it costs

- **One OS thread and one multi-thread tokio runtime per session.** The session
  model every wz C ABI sits on (`wz-capi-core`, its `lib.rs` module doc and
  `drive.rs`) drives each session on a thread of its own, because a C `z_open`
  returns while reading and leasing continue. That holds in pico's
  single-threaded arm too: there, `zp_read`, `zp_spin_once` and
  `zp_send_keep_alive` do nothing, and the session does that work on its own
  schedule (`crates/wz-capi-pico/src/session.rs`, the module doc and the
  single-threaded entry points). Upstream's single-threaded arm does the work IN
  those calls; this is a divergence, not only a cost.
- **Size, measured by the size gate against pico built as the same build**
  (Round 3474): `pico-client` (single-threaded, dials TCP, pub/sub, no
  listener, no scouting, no UDP) is 1,794,085 bytes of text, 4.49 times pico's;
  the other cases are 4.59 to 6.95 times.
- **The cooperative engine is already a client.** `deploy/host-slot-node` is the
  kit's fixed-memory client as a Linux process: the shared session code over
  `wz-runtime-posix`, one thread, no allocator. Built in cargo's release profile with its own
  settings (`opt-level = "s"`, LTO, `panic = "abort"`) it is 125,981 bytes of
  text answering queries, and 142,295 with the getter (measured 2026-10-24 on
  the build host). ⚠ This is NOT a same-condition comparison with pico or with
  the C ABI: it is an executable, so LTO drops everything it does not call,
  while a C library must carry every symbol it exports. It says that the engine
  is small and that the size of the C ABI is in what sits around it; it does
  not say what the C ABI will measure.
- **The coupling is narrower than it looks.** `wz-capi-pico` names
  `wz_runtime_tokio::` 158 times. 103 of them are modules that crate only
  re-exports from `wz-session-core` (`keyexpr_canon`, `keyexpr_match`,
  `locality`, `qos`, `query_sink`, `reply_acceptance`, `reply_sink`, `sample`,
  `sink`; `crates/wz-runtime-tokio/src/lib.rs`). What is the tokio engine's own
  is `session`, `session_glue`, `session_open`, `runtime_impl`,
  `advanced_cache`/`_publisher`/`_subscriber`, `declare`, `node_clock`,
  `retry_period`, `timestamp_source` and `tls_config`, plus everything that
  comes through `wz-capi-core`.

## 3. Decisions

- **D1. One ABI crate, two engines behind a port.** The ABI layer (the C types
  and their layouts, ownership, bytes, key expressions, encodings, config,
  closures and handlers, the platform surface) is written once and knows no
  engine. What touches a session goes through a port that an engine implements.
  Rejected: a second crate per engine (two copies of the layer that is hardest
  to keep byte-exact, which the layout asserts in `lib.rs` exist to protect).
- **D2. The threading model is pico's own, in both arms.** In the
  single-threaded arm the application steps the engine: `zp_read` reads and
  dispatches, `zp_send_keep_alive` sends one, `zp_spin_once` runs one turn,
  and a callback runs inside the call that dispatched it. In the multi-threaded
  arm `zp_start_read_task` and `zp_start_lease_task` start the OS threads that
  step the same engine under the session's lock, as pico's tasks do. Neither
  arm runs an async runtime. There is nothing to choose here: pico has both
  arms, and the engine that serves the first serves the second.
- **D3. The engine is the cooperative runtime's heap profile over the host
  stack.** The C ABI allocates (pico's `z_malloc` is the C allocator), so the
  fixed-memory profile stays the MCU images'. The link is `IpStack`, UDP and
  TCP in one slot type (Round 3478).
- **D4. The new engine grows beside the old one.** It is a build selection from
  its first slice, with a size-gate case that measures it from the first
  slice, and it takes the surface one capability at a time. When it covers the
  single-threaded client surface it becomes that arm's engine; when it covers
  both arms the tokio engine leaves the pico ABI. The zenoh-c ABI (`wz-capi-c`)
  is the drop-in for an application host and keeps the tokio engine; it is out
  of scope.
- **D5. The selection becomes a build-configuration axis.** Until then it is a
  cargo feature of `wz-capi-pico`. The build-configuration runtime axis
  (`deploy/Kconfig*`, `configs/profiles/`, the `wz-config.toml` generator)
  belongs to the session that owns it; the feature maps onto that axis when
  that session agrees the shape.
- **D7. The C session handle is the ABI's, and holds the engine's session as a port.** It points
  at a `PicoSessionHandle`: the engine's session behind the port's `SessionDrive` (open, close,
  the read task, read, spin, keep-alive) and the ABI's own per-session state (role, clock,
  connectivity listeners, admin space), which the ABI keeps itself rather than parking it in
  the engine as an untyped extension. A module of a capability the port does not carry yet
  reaches the tokio engine's session by downcast, which a build without that capability does
  not compile.
- **D8. Both ports are `Send + Sync`, and the cooperative engine earns it with one lock.** A C
  program may call into a session from any thread in pico's multi-threaded arm, and in its
  single-threaded arm promises one thread. The cooperative engine's state (single-threaded
  types, `Rc` among them) lives behind one session lock and never escapes it; a C callback
  runs with the lock released (deliveries are queued under it and handed out after), so a
  callback may call back into its session, as zenoh-pico's may. That is the one `unsafe`
  claim the engine makes, stated where its lock is.
- **D9. The listening role is several faces over one set of registrations (section 7).** A
  session that accepts holds one face for each peer it is linked to, each with the tables its
  peer writes and the queries it asked of that peer, and one registration table of what the
  application declared, which every face is dispatched against. The engine does not keep one
  observer for each peer and replay the application's registrations onto each, as the tokio
  engine's registry does, because the fixed-memory profile already separates the two kinds of
  table and the separation is what the engine needs. D9 holds for a build that takes faces
  beside its dial role's, one with `listen` or `group`. A build of neither holds its dial
  role's face alone: one face in its transport's table (`OneFace`), one set of face tables
  and no index of which face holds which (`OneHolder`), every face read in the dial role, and
  a config that states a face beside it refused by `max_faces`.
- **D6. The compile profile is orthogonal.** A `panic = "abort"` profile for the
  C ABI (`capi-small`) composes with either engine and is measured on its own.
- **Superseded in part (owner, 2026-11-21).** `docs/c-abi-engine-and-memory.md` makes the
  cooperative engine the only engine of the C ABIs, the zenoh-c ABI included, and takes the heap
  out of them (pools: `docs/c-abi-no-heap-pools.md`). D3's heap profile and the last sentence of
  D4 (the zenoh-c ABI keeps the tokio engine) give way to it. D4's build selection gives way
  too: a library has one engine, and `wz-capi-pico` refuses `engine-tokio`, or a capability
  only the tokio engine runs, beside `engine-coop`, `os-posix` or `os-zephyr`, where it used
  to run such a build on the tokio engine. The cooperative forms select `wz-capi-coop`'s
  lent-only receive and send (`rx-lent-only`, `tx-lend-only`), which the tokio engine refuses
  to be built beside, so the C library has one form (E3).

## 4. Steps

1. Take the ABI layer's types from where they live (`wz-session-core`), not
   through the tokio engine's re-exports. No behaviour or symbol changes; what
   is left naming the engine is then the engine's share.
2. Put the tokio engine and `wz-capi-core` behind `engine-tokio` (default on),
   so the crate builds without them.
3. The cooperative engine for the single-threaded client: `z_open` dialling
   `tcp/` or `udp/`, `z_close`, `zp_read`, `zp_spin_once`,
   `zp_send_keep_alive`, `z_put`, the publisher and the subscriber. A
   size-gate case beside `pico-client`, and a round trip against a pinned
   `zenohd` and against pico itself. In two parts:
   - 3a. The engine as a crate (`wz-capi-coop`), implementing both ports, tested against a
     router stand-in over the host's sockets.
   - 3b. The pico ABI over it: an engine feature that builds the client without the tokio
     engine, `z_open` building the session from the C config, the size-gate case, and the
     round trips.
4. The query plane, liveliness and the rest of the client surface, a
   capability at a time, each with its case.
5. The multi-threaded arm.
6. The selection flips for the arms the engine covers; the tokio engine leaves
   the pico ABI.

## 5. Status

- 2026-10-24: this note; step 1 (the ABI layer names `wz-session-core` directly; the size
  gate's cases are unchanged: same exports, every case in budget).
- 2026-10-24: the link the engine needs, ahead of step 3: `IpDriver` takes its buffers as
  parameters, so the slot and the heap profile share it, and `ip_stack::IpLinks` is the session
  shell's `SessionLinks` over a platform's datagram and stream sockets, written once
  (`wz_runtime_posix::links::PosixLinks` on the host). Until then a program with a heap had no
  links over the host's sockets at all.
- 2026-10-24: step 2 begins by moving what is engine-neutral below both engines, the way
  R311y617 moved the encoding id table: the VLE codec to `wz_codecs::vle`, the encoding hint
  conversions and their dialect to `wz_session_core::encoding_hint` (`wz-capi-core` re-exports
  both), and `PublishOptions`, `PlainPutParams` and `PublishError` to
  `wz_session_core::publish_options` (`wz-runtime-tokio` re-exports them and keeps the loopback
  leg, which is its own). The ABI layer now names `Reliability` and `WhatAmI` where they live too.
- 2026-10-24: the port is a crate, `wz-capi-port`: the vocabulary a C ABI and its engine both
  name and `SessionEngine`, the operations the client surface makes (publish, subscribe, hold a
  key expression, match, filter writes, batch, the peers' identities). `wz-capi-core` implements
  it; the pico ABI's key, publisher, subscriber, matching and write-filter state hold
  `Arc<dyn SessionEngine>` and name no engine. Measured cost: pico-client +6 KB (0.3%),
  pico-default +5 KB. The first cut cost 35 KB, all of it a second copy of the registry's drop
  glue: a release build does not share generics across crates, so the trait object must be made
  in the engine's crate (`SharedSession::as_engine`, `#[inline(never)]`) and the boxed session
  freed there; an implicit coercion in the ABI crate brings the copy back.
- 2026-10-24: `SessionDrive`, the C session handle's half of the port (close, the read task,
  read, spin, keep-alive, the zid), and the handle the ABI owns (D7): `z_open` stores a
  `PicoSessionHandle` holding the drive (`SessionState::into_drive`, made in the engine's crate,
  which also frees the session through it) and the ABI's per-session state, which no longer
  rides in the engine as an untyped extension. Measured cost on top of the engine port:
  pico-client +2.5 KB, pico-default +1.9 KB.
- 2026-10-24: step 3a, the cooperative engine (`wz-capi-coop`): `CoopEngine` opens a client
  session to the first of its endpoints that completes the handshake, implements
  `SessionEngine` and `SessionDrive` over session-core's application layer (the observer keeps
  the subscribers, what the peer declared and the matching watches), holds its state behind one
  lock and hands deliveries out after it (D8), and runs a read task as a thread that steps it.
  Its session-core features are the tokio engine's session base less the local loop. Tested
  against an acceptor session on a thread of its own over UDP sockets: the router learns the
  subscriber, a push is delivered only when the program steps the session, a put reaches the
  router, and a write filter holds a put back until the router declares a subscriber (30 runs).
- 2026-10-24: step 3b. `wz-capi-pico` has two engine features: `engine-tokio` (default, and
  selected by every capability only that engine has: peer, scouting, queries, liveliness, the
  unstable API, the TLS and other links, the drive knobs) and `engine-coop`. A build without the
  tokio engine opens its sessions on the cooperative one: `z_open` reads the config as before and
  hands the engine the endpoints, the role, pico's lease and transmit model and zenoh's batch
  size; the engine mints the zid. `link-udp` and `multi-thread` select no engine (the
  cooperative engine dials UDP in every build and runs its read task as a thread);
  `deploy/wz-config.toml`'s pico base names `engine-tokio`, since every build it configures is
  on that engine, and a weak forward counts as a forward there. The size gate
  has `pico-client-coop`: 865,723 bytes of text against pico-client-udp's 1,867,697, 2.15
  times the same pico against 4.63. `client_only_dials_a_listener` (a client build dialling the
  full build's listener, publishing and hearing back) passes on the tokio client, the
  cooperative single-threaded client and the cooperative multi-threaded one; it now calls
  `zp_read` in the single-threaded arm, as pico's contract has the program do.
- 2026-10-24: the cooperative runtime's critical sections on a host. Every borrow of the
  runtime's cells goes through one door, `wz_runtime_coop::cs::with`: by default the
  `critical-section` implementation an image links (an MCU's interrupt mask), and with the
  runtime's `host-lock` a lock of the process, reentrant on its thread, which the engine selects.
  The cooperative pico client then links no `critical-section` implementation and exports its C
  ABI alone, 441 symbols as pico-client (443 before: `_critical_section_1_0_acquire` and
  `_release`, which rustc exported from the cdylib and neither a second version script nor
  `--exclude-libs` could hide). The section holds nothing and enters and leaves out of line: one
  that held the lock's guard put the guard's release at every call site, 16 KB of text; this
  one costs 1.9 KB (867,811 bytes).
- 2026-10-24: a lost link is dialled again (pico's `Z_FEATURE_AUTO_RECONNECT`). The engine's
  link is up, being dialled, or waiting to be, and each step moves it on: a link that ended,
  whatever ended it, takes what its peer declared with it (the observer's link-loss flush, so a
  write filter or matching status that counted on the peer reads false again), and the endpoints
  are dialled at once and then every `redial_ms` (pico's ABI: 1000) while none answers. When a
  handshake completes, the session declares its key expressions, subscribers and Interests again
  under the ids it holds them by, as pico sends its declaration cache again. What is declared
  while the link is down is recorded and sent then. An open no endpoint answers still fails. The
  engine also gained the KeepAlive and Close codecs, which nothing in its feature set had
  brought: without them its keep-alive and close were sent as nothing, a router expired an idle
  session after one lease, and a router's Close was not read. Tests: the session survives a
  router that closes and comes back (the filter shuts, the declarations reach the new router,
  a push arrives), a session that redials none ends with its link, and a session stepped for
  three leases keeps its lease (red without the KeepAlive codec). pico-client-coop: 881,043
  bytes, 2.19 times the same pico.
- 2026-10-24: a read waits on its link outside the session's lock. Until now each pass of the
  link's loop waited one millisecond on the socket, under the engine's lock, so a quiet session's
  read task woke a thousand times a second and a publisher on another thread could wait behind
  it; and a session waiting to dial again had no socket to wait on at all, so its read task spun
  (1.3 million reads in 600 ms, measured). A link the engine opens is now waited on by its owner
  (`IpLinks::waited_by_owner`): its loop reads what is queued and does not wait, and the link
  hands out a wait on a duplicate of its socket's descriptor (`SessionDatagramLink::readiness`)
  that a read makes before it takes the lock, for at most `idle_wait_ms` (pico's ABI: 100, pico's
  socket timeout), returning as soon as input is queued; a link that already holds a whole batch
  says so (`holds_input`) and is not waited on. A secure channel holds bytes of its own that the
  socket's wait would not see, so it gives no wait and keeps waiting in its loop. While no link is
  open, a read sleeps until the next dial, at most the same wait. Tests: a quiet session makes 8
  reads or fewer in 600 ms (258 with the loop's wait), its read task wakes for a push in under
  60 ms, and a session waiting to dial makes 8 or fewer. pico-client-coop: 888,223 bytes, 2.20
  times the same pico.
- 2026-10-25: queries, step Q1: the answering end on both engines. The queryable joins the port:
  `declare_queryable_on_wire` / `undeclare_queryable` on `SessionEngine` (an engine without one
  in its build answers `None`), and the vocabulary a queryable's callbacks are minted with:
  `QueryHolder` (what the face's queries are held through, and whether its session is closed)
  and `HeldQuery` (a query kept past its callback, answering on its own route, its Final owed
  until it is dropped). The tokio engine translates them to its face sessions and held queries;
  pico's `query.rs`, the admin space and the advanced cache declare through the port, and pico's
  `queryable` forwards to whichever engine the build has. On the cooperative engine
  (`wz-capi-coop`'s `queryable`) every query is held: a C callback never runs under the
  session's lock (D8) and the observer calls a queryable inside its dispatch, so the engine's
  queryable only copies the query out and holds its Final; the callback runs when the deliveries
  are handed out, its replies go out on the query's link, then its hold is let go, and the
  dispatch's Final waits for the last hold. Each link has a generation, so an answer to a query
  from a lost link reaches no new router. Tests: the engine against a router stand-in (a reply
  and then the Final, from a callback that steps the session from inside itself; a kept query
  whose Final waits for its drop), and pico's `client_only_dials_a_listener` with the full
  build's listener asking (`get <key>` on its input, no consolidation): a reply at once, a late
  reply from the program's thread, and the end only when the copy is dropped, on the tokio
  client and on the cooperative one in both arms. pico-client-coop 888,143 bytes (it has no
  queryable).
- 2026-10-25: queries, steps Q2a to Q2c: `z_get` on both engines. The get's options
  (`QueryOptions`, with the default timeout and the consolidation it resolves to) moved down from
  the tokio runtime to session-core (Q2a), so the port names them. The cancellation token moved to
  the port (Q2b), and the get joined it: `get_on_wire` on `SessionEngine` asks a query with
  those options, minting one reply callback per leg, whose drop is that leg's end, and records
  each leg's undo with the get's cancellation fan; pico's `get.rs` and the querier ask through it.
  On the cooperative engine (`wz-capi-coop`'s `query`, Q2c) a get has one leg, to the link's peer,
  registered with the observer as the tokio engine registers its own: request id, deadline
  (rounded up, so it never ends before its timeout), accepted reply keys and consolidation. The
  entry's sink only queues an owned copy of each reply and, from a guard it owns, the leg's end;
  the deliveries hand both out with no lock held (D8), the end as the drop of the callback.
  Every step sweeps the deadlines, and an idle read waits no longer than the next one. A
  cancelled token unregisters the entry and drops the callback at once, with no step; a lost
  link ends every leg it carried. The querier still needs the tokio engine: it watches whether
  a queryable matches, a plane the cooperative engine does not have yet. Tests: the engine
  against a router stand-in (a reply and then the Final, from a callback that steps the session
  from inside itself; zenoh's timeout reply at the deadline and not before; a cancel that
  returns once the callback is dropped; a lost link that ends the get), and
  `client_only_dials_a_listener` asking the listener's queryable (a reply, then the end) and a
  key nobody answers (the end alone), on both engines. pico-client-coop 888,951 bytes (it has
  no query).
- 2026-10-25: queries, step Q2d: the querier on both engines. A matching listener counts what a
  write filter on its plane counts: `declare_matching_listener` on `SessionEngine` takes the
  plane, so a querier's listener watches the peers' queryables, only complete ones for a target
  of `ALL_COMPLETE`, as zenoh's querier asks. pico declares a listener on its entity's write
  filter, so pico's `WriteFilter` declares it here too, from the plane, key and local switch the
  filter was made with, and retracts it with the filter; the publisher, the advanced publisher
  and the querier keep no list of their own, and a background listener goes with its entity.
  The cooperative engine keeps each listener in the registry of its plane, with the criterion its
  filter reads. The tokio engine installs a querier watch through a querier whose target is
  `ALL_COMPLETE` when the plane requires it (it counted any queryable before), the zenoh-c
  querier's poll and listener read its target the same way, and its requesting end now hears
  the peers' queryable declarations without the answering end: a querier built without
  `queryable` matched nothing and sent no get. pico's querier is the port's, and the
  `engine-tokio` gate on it is gone. Tests: the engine against a router stand-in (a listener on
  any queryable and one on complete queryables, told apart by a queryable that is not complete,
  with a subscriber as the CONTROL), and `client_only_dials_a_listener` asking through a querier
  that its poll and its listener say matches, beside an `ALL_COMPLETE` querier that nothing
  matches and whose get ends at once, with and without the answering end, on both engines.
  Layer C1co runs those four builds against the full build's listener, in a job of its own.
  pico-client-coop 890,395 bytes.
- 2026-10-25: liveliness, step L1: the token and the subscriber on both engines. The port names
  a token (`declare_liveliness_token_on_wire`, its retraction naming its key as zenoh-pico's
  always does) and a liveliness subscriber (`declare_liveliness_subscriber_on_wire`, with or
  without history, retracted as any subscriber is), with session-core's `LivelinessSample`; pico's
  token, its subscriber and the background form go through it, the background form now declaring
  its key and asking on it as pico's does. The cooperative engine (`wz-capi-coop`'s `liveliness`)
  announces each token over its link and again over each new one, and keeps it with the
  observer's local tokens, so a peer that asks later is answered; a liveliness subscriber is the
  observer's, its Interest sent again over each new link, and its sink only queues an owned copy
  of each sample, handed out with no lock held (D8): a token declared or retracted, the ones alive
  when it asked for history, and each token of a lost link as it goes. A token answering a history
  Interest reaches only the subscribers that asked for history, session-core's rule after
  zenoh's. Tests: the engine against a router stand-in (a token seen and retracted with and
  without its key; a subscriber hearing the router's tokens on its key alone; history told the
  tokens the router only held; a lost link taking the router's tokens and a new router told the
  session's), and `client_only_dials_a_listener` holding a token the listener sees and hearing
  the listener's, on both engines (Layer C1co, now with `liveliness`). The liveliness get stays
  with the tokio engine.
- 2026-10-25: liveliness, step L2: the liveliness get on both engines. `liveliness_get_on_wire`
  on `SessionEngine` asks which tokens are alive on a key with the contract of `get_on_wire`: one
  reply callback minted per leg, whose drop is that leg's end, each leg's undo recorded with the
  get's cancellation fan; `0` is the platform default timeout and never none, as pico rewrites
  it. The tokio engine keeps its per-face fan behind it. The cooperative engine
  (`wz-capi-coop`'s `liveliness-get`) registers one leg with the observer's liveliness gets
  under its Interest id and sends the Interest; the entry's sink is the query get's (it only
  queues an owned reply and says the leg's end from a guard it owns, D8), a pending leg now says
  which registry its entry is in, and every step sweeps both registries' deadlines, an idle read
  waiting no longer than the earlier of them. An expired snapshot delivers zenoh's timeout reply
  before its end; a cancelled token and a lost link end the leg as a query's do. pico's
  `z_liveliness_get` is the port's, sharing its fan (cancellation, leg ownership, drop order)
  with `z_get`; its `liveliness-get` feature selects neither engine. Tests: the engine against a
  router stand-in (the tokens alive on the asked key and not the one beside it, no token and the
  DeclFinal alone, a deadline, a cancel with no step, a lost link), and
  `client_only_dials_a_listener` asking the listener which tokens are alive, on both engines
  (Layer C1co, now 6 and 5 a leg).
- 2026-10-25: the unstable API on the cooperative engine (step U1). pico's `unstable-api` required
  `engine-tokio` for no reason the code held: `wz-capi-core`'s feature of that name is an empty
  marker its own code reads, and everything the ABI does behind it (entity global ids, the
  sample's reliability and source info, `z_reply_replier_id`, the cancellation token and the
  option fields that carry them) goes through the port. The feature now selects neither engine, and
  the cooperative client builds with it unchanged, which the reference pico of the test lanes
  (`-DZ_FEATURE_UNSTABLE_API`) needs of a build that stands in for it. A new size-gate case
  measures it: pico-client-coop-unstable is 894,893 bytes of text (891,491 without it), 448
  exports (441), 2.21 times the same pico. Tests: `client_only_dials_a_listener` on both engines,
  with a global id that names its session and is not the session's own, a get that refuses a
  token already cancelled (nothing sent, its closure dropped) and one that carries a token
  nobody cancels (Layer C1co, now 7 and 6 a leg).
- 2026-10-25: delivery to the session's own subscribers on the cooperative engine (step S1,
  `local-subscriber`). A put goes out on the link and then to the subscribers of the session that
  made it, as zenoh-pico's `_z_write` does: session-core's loopback fires the ones whose origin
  admits it, what they queued is handed out with no lock held (D8), so a callback runs inside the
  put, and a destination of the session alone sends nothing on the link while one of peers alone
  reaches no subscriber of its own. The loopback's sample is one assembly in session-core
  (`PublishOptions::loopback_sample`), which the tokio runtime's loopback leg now calls in place of
  its own copy. A write filter or a matching listener that counts the session's own entities counts
  its subscribers too, so a publisher matches while the session has a subscriber of its own and
  stops when it is retracted (the registry asks for the local half and is told after each local
  declaration); a plain put that such a subscriber wants gives way to the general publish. Off,
  which is pico's default build, none of it is linked. Local delivery to queryables (a get reaching
  the session's own queryable) is the next step. A new size-gate case measures it:
  pico-client-coop-local is 898,019 bytes of text (891,519 without it), 2.22 times the same pico.
  Tests: the engine against a router stand-in (a put by destination and by origin, the filter and
  the listener counting and not counting) and `client_only_dials_a_listener` (a publisher matching
  the session's own subscriber and handed a put before the call returns; Layer C1co, now 8 and 7
  a leg).
- 2026-10-25: delivery of the session's own get to its own queryables on the cooperative engine
  (step L-q, `local-queryable`). A get goes out on the link and then to the queryables of the
  session that made it, as `_z_session_deliver_query_locally` does after a send that succeeded:
  the observer's queryable only copies the query out and holds its Final, as for a peer's query,
  and what it queued is handed out with no lock held (D8), so a callback runs inside the get. The
  query is held under a generation no link has (`0`; the first link's is `1`), so its replies and
  its Final reach the get's own pending entry and never a link, and the Final is owed at once, so
  it comes when the last callback, or the last copy a callback kept, has answered. The pending
  entry expects one Final for the link's peer and one for the session; a get for the session alone
  takes a request id with the high bit set, which no id the link allocates has, and one with no
  link up asks only the session. The loopback's Query body is one assembly in session-core
  (`QueryOptions::loopback_query`), which the tokio runtime's loopback leg now calls in place of
  its own copy. A querier's write filter or matching listener that counts the session's own
  entities counts its queryables too (the registry is told after each local declaration), under
  the queryables' own switch and not the subscribers'. Off, which is pico's default build, none of
  it is linked, and pico's `local-queryable` no longer selects the tokio engine. Two new size-gate
  cases measure it: pico-client-coop-query (the requesting and answering ends) is 1,137,368 bytes
  of text, and pico-client-coop-local-queryable is 1,151,161, 13,793 more. Tests: the engine
  against a router stand-in (a get for the session alone, for any destination waiting for the
  peer and the session, for peers alone asking no queryable, a kept query holding its get open,
  the filter and the listener counting and not counting) and `client_only_dials_a_listener`
  (a get for the session alone answered by the session's own queryable, a querier matching while
  it stands; Layer C1co, now 9 a leg with the answering end and 7 without).
- 2026-10-25: the connectivity plane and the admin space on the cooperative engine (step C1).
  Both read what a session reports of its peers, so the model moved out of the tokio engine:
  `wz_session_core::face` holds `FaceSnapshot`, `LinkSnapshot`, `GroupLink`, `FaceEventKind` and
  the sink type, and builds a snapshot from a session's own `SessionLinkActions`, which both
  engines hold; `wz-capi-core` re-exports them, so the zenoh-c ABI keeps its paths. The port
  gains `face_snapshots`, `watch_faces` and `unwatch_faces` (provided answers: no faces, nobody
  told), and `ListenerSet`, a std-only fan-in the pico plane needed from `wz-capi-core`, now lives
  in the port. The tokio engine implements them over its face registry (a joined group's members
  after its unicast faces, as the plane listed them); the cooperative engine, behind its own
  `connectivity` feature, reports the one face it stands on and queues an event when the link
  comes up or is lost, handed out where its other deliveries are, with no lock held, so a sink
  that lists the transports from inside the event finds the session free. Events are queued only
  while something watches, and a watcher that came after the open reads the standing faces for
  its history, as pico's listener does. The cooperative links name their kind (`IpDriver`
  answers `link_subject`), so a link reads streamed or not; the NICs read undetermined. The pico
  modules no longer reach the tokio engine: the connectivity plane reads and watches the faces
  through the port, and the admin space declares its queryable through the port and lists the
  unicast faces (a group member is a transport the plane lists and these documents do not). The
  pico `connectivity` and `admin-space` features select neither engine; the admin space implies
  the cooperative engine's face reporting. Two new size-gate cases measure them:
  pico-client-coop-connectivity is 950,729 bytes of text and pico-client-coop-admin-space
  1,091,379; a build with neither pays 1.3 KB (878,615 against 877,351), which is the port's
  provided methods and the link kind. Tests: the engine against a router stand-in (the face it
  stands on, a watcher told of its loss and of the link dialled again, no event for the face the
  open brought up, a sink that reaches back into the session, a watcher that stopped) and
  `client_only_dials_a_listener` (a transport listed with its streamed link, a listener with
  history told of it and of its departure, the admin space answering the listener's get and
  silent once stopped; Layer C1co, now 11 a leg with the answering end and 8 without).
- 2026-10-25: scouting, step Sc1 of four: the window as a value a host pumps. `z_scout` and the
  open-time lookup run an active-scouting window: one Scout out, Hellos back, a budget. Its rules
  were in the tokio runtime's `scouting_glue` under a tokio link driver and a tokio timer, though
  nothing in them is tokio's. They are now `wz_session_core::scouting_host`: the actions and the
  Hello decode, the generated machine's builder, and a pump of free functions (`open_window`,
  `window_sent`, `window_datagram`, `window_tick`, `window_resolved`, `window_outcome`) that a host
  calls with the datagrams it received and the time it read; `ScoutWindow` holds them as one
  value. The tokio drive loop is now a shell over the pump (a `select!` between its driver and its
  timer), and `ScoutingActions` and `ScoutActionsBinding` stay nameable from the runtime as
  aliases over the session's types, so no caller moved. The behaviour is unchanged: the 15 tests
  of `scouting_glue` pass over the pump. Next: the multicast socket construction (`McastPlan`,
  its config and the interface facts under it, now in the tokio crate) into a runtime-neutral
  crate both hosts use (Sc2), a blocking window over it for the cooperative build (Sc3), and the
  pico `scout` feature without the tokio engine (Sc4).
- 2026-10-25: scouting, step Sc2 of four: the host's network facts and the multicast sockets
  leave the tokio runtime. A new crate, `wz-host-net`, holds what a hosted operating system tells
  a node about its network and the sockets built from it, with no runtime in it (`std`,
  `socket2`, `libc` or `windows-sys`). `link_interfaces` moved whole, with its tests: which
  interfaces exist and can carry multicast, which index an address selects, what an `#iface=`
  names, what an unspecified listener stands for. `multicast` is the plan under a multicast
  socket, which was private to `UdpDriver`: which interface an `#iface=` names, what an unpinned
  link joins and sends on, whether a refused membership ends the bind, the loopback policy, the
  hop limit. `bind_joined` and `bind_sender` answer a bound, non-blocking `socket2::Socket` and the
  group address its datagrams go to. The tokio runtime keeps every public path
  (`link_interfaces` is re-exported, `McastSocketConfig` stays and converts to the neutral one at
  the socket), adopts the socket with `UdpSocket::from_std` and sets `#dscp=` through its own
  socket type, which is the one thing it does not hand over. Behaviour is unchanged: the 13
  multicast-config tests of the tokio crate pass over the neutral builders, the moved tests pass
  in the new crate (32, and 41 with `locator-iface`), and the builders gained tests of their own
  (the hop limit and the default read back from the kernel, the group bind on unix, the link's
  default interface against a scout's, a membership the kernel refuses, a `#join=` of the other
  family). The crate joins the platform workflow's trigger paths, the feature-surface census
  (`locator-iface`, prose, as `wz-capi-core`'s row is) and the non-default test legs.
  `PosixGroupTransport` of `wz-runtime-posix`, which joins a group by raw `libc` for the slot
  profile, is not touched. Next: a blocking scouting window over these sockets for the
  cooperative build (Sc3), and the pico `scout` feature without the tokio engine (Sc4).
- 2026-10-25: scouting, step Sc3 of four: the blocking window of the cooperative build. A new
  feature `scout` of `wz-capi-coop` adds the module `scout`, a window a program runs on its own
  thread: the group socket is joined as an extra receive member, one ask socket is pinned to each
  interface that can carry multicast, one Scout leaves by them, and the loop reads every socket,
  pumps `ScoutWindow` and reads the host's clock until the machine resolves. It sleeps two
  milliseconds when nothing arrived and drops a member whose read fails, so one interface going
  down does not end a window the others can still answer. It is generic over the engine's
  `ClockSource`, as the engine is, and it opens no session: `z_scout` needs none, so scouting is
  a plane beside the engine and not a method of its port. The rules the window shares with the
  tokio one are no longer copies: the locator grammar, the defaults, the tick and the order the
  peers are handed over (after the window, last responder first) moved into
  `wz_session_core::scouting_host`, with their tests, and `wz-capi-core::scouting` re-exports
  them. The window's tests run over loopback sockets with a responder thread standing in for the
  group, so they need no multicast host: a survey runs its whole budget and collects every
  answer, a lookup ends at the first, a window nobody answers ends empty at its deadline, our own
  Scout and a Hello that does not decode or advertises no address are named and passed over, a
  dead ask socket does not end the window, and the group socket asks when no other can. Next: the
  pico `scout` feature and the open-time lookup without the tokio engine (Sc4).
- 2026-10-25: scouting, step Sc4 of four: pico's `scout` runs on either engine. The feature no
  longer selects the tokio engine: it names the session's scouting vocabulary and turns the window
  on in the engine the build has (`wz-capi-core?/scout`, `wz-capi-coop?/scout`), so a cooperative
  client scouts, and `z_open` with no locator finds a node, with no tokio runtime linked. The
  plane picks its window by the rule `z_open` picks the engine by (the tokio engine whenever it is
  in the build): a small `window` module with `run` and `first`, over `wz_capi_core::scouting` or
  over `wz_capi_coop::scout` with the host's clock. Pico's own copies went: its Ipv4-only locator
  parser (the session's parses an IPv6 group too) and the three defaults. The existing test of an
  open that names no locator and finds nobody runs on the cooperative build too, as a fifth leg of
  Layer C1co; the size gate gained `pico-client-coop-scout` (961,479 bytes of text, 2.34 times
  the same pico, with no symbol of the tokio engine). What this step does not witness is an
  answered window on the cooperative build: the window's own tests answer over loopback, and a
  router that answers a real multicast group is the hosted leg's. Section 6 now stands at the
  listening role and the advanced plane, then the engine flip.
- 2026-10-25: the cooperative engine's declarations take the replay cursor of the
  `declaration-sync-pacing` policy. `Core::redeclare` told the six lists to a new link in one
  call and ignored every refused send. It is now one `ReplayCursor` per link in
  `engine/replay.rs`: the lists in a fixed order are the sequence (key expressions, subscribers,
  Interests, queryables, tokens, liveliness subscribers), an entry's place is its kind's offset
  plus its index, and a link that comes up begins the cursor and sends the first turn. `poll_link`
  sends the next turn when it is due, and the read's idle wait is shortened to it, so a paced
  session moves on its own clock as the slot node does. Every live push into or removal from a
  list asks the cursor first: a declaration the replay has not reached is stored and sent in its
  turn, one behind the cursor is sent at once, a retraction of an entry the peer was told of is
  sent and one it was not told of is dropped in silence. A key expression the link refuses is not
  made and leaves the cursor as it was; any other live send that is refused counts as told, as it
  always has here. A lost or ended link discards the cursor. Without the `declaration-sync-pacing`
  policy a turn is the whole sequence, so a build with the policy off sends the frames it sent
  before, and the one change in it is that a send the link refused during the replay is retried
  from the entry it failed on, a millisecond later, and not dropped. `CoopEngine` gains
  `set_replay_pacing` (a caller that wants a pace regardless of the build) and
  `declarations_synced`. Five tests over the router stand-in: a burst a turn and an interval
  between, a declaration made during the replay told once, a retraction sent only if the peer was
  told, a replay cut short by a lost link begun again on the next, and the unpaced single turn.
  Not on this engine: a synced query, which needs a reader of the
  peer's finals that the heap host's bookkeeping does not give an engine with no owned frames.
- 2026-10-25: the advanced plane, surveyed (`docs/advanced-pubsub-on-a-neutral-core.md`). The
  publisher and subscriber exist once, in the tokio crate (13,314 lines across five files, 8,486 of
  them the subscriber), and a cooperative pico build may not link that crate. The structure chosen
  is a new crate whose rules are pure and read no clock, the publisher's beacon and the subscriber
  as state machines of events and commands that each engine drives as a host, and the
  periodic jobs (heartbeat, periodic recovery queries, retention sweep) as ticks. The note
  records what each unit depends on, the five steps (neutral parts, vocabulary, publisher,
  subscriber, retirement behind a differential test and the interop tests), what a cooperative
  host cannot give (a tick is as late as the next read), and the gates each step moves.
  `time_range` exists in two readings (the tokio crate's and the zenoh-util family's), and the
  family's session agreed they stay apart. Step 1 is done: the `@adv` grammar, the `_time`
  selector and the cache ring are in `wz-ext-pubsub`, and the node's time (wall clock, node HLC,
  fallback stamper) is in `wz-node-time`, both re-exported by the tokio crate at the old paths.
  Step 2, the vocabulary, corrected the survey: the subscriber's decisions are one pure `State`
  that takes events and returns the requests to issue, so the machine moves as it is with its
  clock made an argument, and the host's part is the gets, their cancel, the two timers and the
  declarations (see the note's section "The subscriber's vocabulary").
  Step 3, the publisher, moved the composite and the plane trait to `wz-ext-pubsub` and found the
  engine port already carries what the pico plane declares, so the cooperative engine needed one
  thing added and not a set of declarations: periodic jobs. `SessionEngine::start_ticker` and
  `stop_ticker` (with `Ticker`, which stops its job when dropped) are implemented by the tokio
  session as a task of the `net` runtime and by the cooperative engine from the call that steps
  the session, where the wait of a read is cut short to the job's time and the job runs after the
  step with no lock held. The pico plane's heartbeat timer is that job.
  Step 4 moved the subscriber's options, plans and machine to `wz-ext-pubsub` and wrote its host
  over the port (`EngineSubscriber`: the declarations, the gets, the two jobs and the teardown),
  which needed one more thing of the port, the engine's own clock (`SessionEngine::now_ms`).
- 2026-10-26: pico's advanced module over the port. Its publisher and subscriber entry points
  call the neutral crates (`wz-ext-pubsub`, `wz-node-time`) and the port, and the `advanced`
  feature no longer selects the tokio engine, so a cooperative pico build declares an advanced
  publisher and an advanced subscriber. The subscriber had been declared on the tokio session's
  registry (`declare_advanced_subscriber_declaring_keys`); it is now an `EngineSubscriber` on the
  session's engine, and the background form runs it in the background where it had leaked its
  state. The tokio engine's own subscriber stays for the zenoh-c ABI and for the runtime's
  users. First witness on the cooperative engine: a subscriber declared after a publisher put is
  handed the publisher's cache and then its live puts in order (`client_only_dials_a_listener`,
  `mod advanced`, run on both engines by Layer C1co). The engine's own tests (`tests::advanced`)
  run the subscriber's host on it against a stand-in that plays the publisher, answering out of a
  real cache ring: the gap recovery, the heartbeat, the periodic re-ask and the detection of a
  publisher that appears late, each of which the scripted-engine tests had proved rule by rule
  and none of which had run on an engine, and a get answered with several replies.
- Next: the rest of section 6, one step each.
- Earlier plan note: the engine port proper. A `SessionEngine` trait holds what the single-threaded client
  calls on a session; the tokio engine implements it first, `session_state` returns the selected
  engine's session, and the modules of capabilities the cooperative engine does not have yet
  (query, liveliness, scouting, the advanced publisher) build with the tokio engine only.
- Earlier plan note: step 2, the engine port. What the ABI layer calls on the tokio engine is
  `wz_capi_core::faces::SharedSession` (publish in six forms, key expression declarations,
  liveliness, the face registry) and `drive::SessionState`; the port is the subset the
  single-threaded client calls, and the tokio engine implements it first.

## 6. Open

- The listening role, designed in section 7 and not yet built.
- How the selection is spelled on the build-configuration axis (D5).

## 7. The listening role (decision D9)

pico's `z_open` with a `listen` endpoint accepts peers, and in `mode=peer` a session is both
dialled and dialling. The cooperative engine has one link (`Core::link`, up, being dialled or
waiting to be) and one observer, so it is a client. What follows is read from the code as it
stands (`crates/wz-capi-coop/src/engine.rs`, `crates/wz-session-core/src/{observer,slot_observer,
peer_tables}.rs`, `crates/wz-runtime-coop/src/{session_drive,ip_stack}.rs`) and is a design, with
what each step proves; nothing here is built.

### What the engine holds today, and what a second peer breaks

- One `ApplicationLayerObserver` holds what the application registered (subscribers, queryables,
  local tokens) AND what the peer wrote (its key aliases, the subscribers, queryables and tokens
  it declared, its interests, the replies and Finals its queries are owed), and the requester
  side of the session's own gets. A wire id is scoped by its transport session, so two peers'
  tables cannot be one table: both number their aliases, declarations and requests from 1.
- One `Replay` says how much of the session's declarations the link's peer has been told, one
  `generation` names the link a query came in on (`QueryPlane`), one `FacePlane` snapshot lists
  the transport.
- The link layer opens a UDP acceptor that takes the first `InitSyn` and no other (`SessionLinks::
  open_acceptor`). A peer-accepting stack exists beside it, for the slot profile and for streams
  only: `Accept<D>` and `IpAcceptor` (`wz-runtime-coop`, under `session-slot`), which a node's
  loop polls and which yield one driver for each `tcp/` connection taken off the port. A UDP
  socket is one peer, so a UDP face for each peer needs the datagrams demultiplexed by their
  source address, which nothing does yet.

### The shape: registrations once, tables per face

The tokio engine's registry (`wz-capi-core::faces`) gives each face a session and an observer of
its own and replays every application registration onto each, so one subscriber is N callbacks
and one queryable N handlers, which the port's factories (`SubscriberSink`, `QueryableSink`)
were written to allow. The fixed-memory profile took the other cut: `SlotObserverOf` holds what
the application registers, once; `PeerTables` holds what one peer writes, one set for each
session; `Requesters` holds the pending queries of one session; and `dispatch` takes the
session's tables as arguments, so one observer serves every session and holds none of their
state. That is the cut a listening engine needs, and it is not a second way of doing the same
thing: it is the same registry with the per-peer part made explicit, which the heap observer
bundles. D9 chooses it, for these reasons.

- A registration is made once and read once. A sample from two faces reaches one callback, where
  N copies of a callback would be N things to keep consistent with each other and with the C
  program's own state.
- A flood on one face fills that face's tables and no other face's.
- The two profiles stop having two implementations of the dispatch order, which the module
  documentation of `slot_observer` states "step for step" as a promise two files keep.

### What was not as is, and is now

`slot_observer` was compiled only with `bounded-heapless` (the fixed backing, which flips the
build's whole storage policy to static), so a heap build could not name it. Its `dispatch` takes
`PeerTables` and `Requesters` of the BUILD's policy, which in a heap build is the heap's, so the
gate was the only thing in the way and nothing in the observer needed to be made generic: the
module compiles in a heap build as it is (L0, below). The AP observer stays as the tokio
engine's until it is rebuilt as `SlotObserverOf<HeapSinks>` over one `PeerTables` and one
`Requesters`, which is the end state and is not this work.

### The steps, each of which stands alone and proves what it says

- **L0. The observer in a heap build. Done.** The module is no longer gated on the fixed
  backing; `tests/it/files/slot_observer_heap.rs` holds, in a heap build, that two peers numbering from the
  same ids are each served under their own, that two peers asking with one request id are each
  answered on their own session's send path with the Final after the replies, and that for one
  session it sends (byte for byte) and delivers what `ApplicationLayerObserver` does. The module's
  own unit tests, which compare the two observers, run in the heap build too. Layer C1g runs the
  file.
- **L1. The engine on it, with one link. Done.** `Core` holds one `Registry`
  (`engine/registry.rs`): the `SlotObserver`, the link's `PeerTables` and the session's `Requesters`,
  and dispatches against them. The engine's whole suite (56 tests with every plane on) and the
  cooperative legs of Layer C1co pass unchanged. Two things were not as the application observer
  had them. A subscription registered after a peer's interest is owed that peer a push, which the
  application observer staged as it was told and the slot observer leaves to the peer's side to
  read off the table's epoch (`SubscriberPeer::reconcile`), which nothing in the tree called: the
  registry calls it before each drain, and `SlotObserver::flush_pending_replies` drains the replies
  alone so the `Final`s stay held behind the callbacks that may still answer. And the size: the
  eight cooperative cases grew 13,704 bytes (the client) to 24,848 (the admin space) on pc2, which
  the budgets now state; of the client's, the observer's dispatch is the same size as the one it
  replaces and the rest is the peer tables' construction and drop, the reconcile, and code the
  compiler placed differently. The builds that answer queries grow about 9,000 to 11,000 more,
  which is not yet attributed.
- **L2. A face table. Done.** `Link` is a face: `Core` holds `Face { id, link, replay }` for
  each, the dial role's first at `DIAL_FACE` (`1 << 62`, as `wz-capi-core` keeps it) and never
  removed, and the registry holds the matching `FaceTables { peer, gets }`. The generation is the
  link's (`Wire`). Each decision of the step:
  - A declaration is told to every face that is up, each with a replay cursor of its own, and a
    face that comes up is told all the session holds; a refused key alias is made over, and the
    faces that took it take it back.
  - A publish, a plain put, a batch and a keep-alive go to every face. A get is one leg for each
    face up and one for the session's own queryables (`local-queryable`), which the port's
    `get_on_wire` documents and the tokio engine already issues; the session's own leg is
    registered under an id no link hands out and outlives every link. It used to share the
    peer's entry (two Finals), so a test that asked the default destination of an engine with
    `local-queryable` counted one leg and counts two now.
  - A write filter reads every face's peer; a matching listener flips when the LAST face's peer
    lets go. That needed the dispatch of one face to read the others: `slot_observer`'s
    `OtherPeers`, which `dispatch_event_among` and `flush_declarations_on_link_loss_among` take
    (monomorphic, so a slot image that has no other face pays nothing) and the registry
    implements over the other faces' tables.
  - A query is answered to the face it came in on. The query plane named a query's link by the
    one dialled last, which is right for one link and wrong for two (a query on the older link
    was answered to the newer, and its Final went out with no reply); a face now says its own
    generation as its frame is dispatched.
  - A face whose link is lost takes its peer's declarations with it and is dialled again if it
    is the dial role's, and is removed if it is not. A face that is not the dial role's comes
    from `CoopEngine::attach_face`, which dials one more endpoint (L3's accepted faces take the
    same road).
  - `read` waits on the readiness of the one link that has something to wait on, and looks at
    several a millisecond apart (`IdleWait::Sleep`); L3 measures a multiplexed wait.

  The proof: the whole suite as it was, bar the expectations of a default-destination get
  (`tests::face_table::`, four new tests, run the session on two routers: a declaration and a
  put reach both, a get is two legs that end with the last Final, a filter and a listener count
  both peers and flip only when the last lets go, a query is answered to the router that asked
  and a lost face leaves the other), the cooperative legs of Layer C1co, and the eight
  cooperative cases of the size gate, which grew 17,220 to 24,520 bytes on pc2 (the budgets
  state it, and the symbols of the scout build say where it went).
- **L3. The acceptor, for `tcp/`. Done.** Behind the feature `listen`. The face table takes a
  face when the accept side yields a link, and loses it when its lease ends, its peer closes or
  its handshake does not complete. Each decision of the step:
  - The link layer gained the accepting side where the heap profile's links are, not the slot
    profile's `Accept` (which is a different seam: a value the node polls, over a driver in a
    slot). `SessionLinks::open_listener` answers `Unsupported` by default, so lwIP, Zephyr and the
    in-memory network write nothing; `LinkListener<P>` yields one `OpenedLink` for each
    connection. A stack that listens does it through `StreamDial::listen`, which `PosixTcpDial`
    overrides with `PosixTcpListener`; the stream an accept yields is the stream a dial does, so
    the link over it is the one a dial opens. `IpLinks` keeps what shapes its links (`LinkShape`)
    once, for its dials and its listeners. UDP (source-address demultiplexing) and `tls/` stay
    `Unsupported`, each its own sub-step.
  - The role is the handshake's alone. `open_wire` is what `dial_endpoint` was after the link
    was opened, run in either role; an acceptor is given the session's entropy to mint its cookie
    nonce from (without one it refuses every handshake, as session-core fails closed), so the
    session's source is shared behind a lock (`SharedEntropy`) and `open` asks it to be `Send`.
  - `Link::Dialing` is `Link::Opening`: a handshake under way, the dial role's or an accepted
    link's. An accepted face that does not complete is removed, as an attached one is.
  - The bounds are the config's, held to the session's limits `MAX_ACCEPT_PENDING` and
    `MAX_FACES`, whose defaults are upstream's: `accept_pending` (handshakes under way, 100) and
    `max_faces` (faces besides the dial role's, 1000, zenoh's `max_sessions`), and at the pico
    preset zenoh-pico's, one and ten (`docs/c-abi-no-heap-pools.md`, section 9.6); a connection
    past either is accepted and closed unread, as the
    slot profile's `Accept` does, so its peer learns the node is full and no connection waits in
    the kernel's queue for a handshake that never starts. How long a handshake may take is
    `timeouts.accepting_inactivity_ms`, and the face's own deadline is the same number.
  - `CoopConfig::listen` states the ports. A session that dials nothing and listens is open once
    it is bound; one that does both opens on its dial, which is L5's start. `listening()` reads
    the bound endpoints back, since a port of 0 is the stack's to choose
    (`parse_listen_locator`).
  - `read` waits on every link and every port at once. `LinkReadiness` gained a `handle` and
    `wait_readable_among`, and `wait_any` gives the stack the whole set: the host polls the
    descriptors together; a stack that cannot keeps the bounded look at the first, a
    millisecond. This is the measured choice: the look wakes an idle listener about a thousand
    times a second for as long as it holds a face, and the multiplexed wait once for each idle
    wait (`an_idle_listener_waits_on_its_port_and_its_links_together`).

  The proof: `tests::listen::`, five tests of the engine against itself over loopback. A listener
  with no face is open and states its port; two clients publish and the listener's subscriber
  hears both; one get from the listener is one leg for each face and ends with both Finals; a
  client that goes takes its face and the other goes on. A connection past `max_faces` and one
  that never speaks are each closed, with a control that the same connection is kept inside the
  bound; one past `accept_pending` waits on its port, untaken, until a handshake ends.
- **L4. The ABI. Done.** pico's `z_open(listen)` and `mode=peer` run on the cooperative engine.
  Each decision of the step:
  - `peer` selects no engine (`peer = ["scout", "wz-capi-core?/peer", "wz-capi-coop?/listen"]`):
    the tokio engine accepts what the runtime has and the cooperative engine the `tcp/` links its
    stack listens on. What only the tokio engine has (`tls/`, `quic/`, `ws/`, serial, gossip)
    selects it by its own feature, so a build with `peer` and `engine-coop` and none of those is
    the cooperative peer. A multicast group is no longer among them: `multicast-transport` and
    `multicast-declarations` select no engine, and the cooperative engine joins a group as a face
    of its own, on the host's sockets or over a transport the program supplies, with the same
    declarations, the same keyexpr aliases and the same congestion rule on its send queue as the
    tokio engine's group (`wz-capi-coop/src/engine/group.rs`). With `multicast-declarations` it
    reads each member's keyexprs by that member's own declarations, as the tokio engine's group
    does: the group's records are still read where the datagram lies, each under the tag of the
    member that sent it, and the face keys its aliases by tag and id, at most `MAX_MEMBER_KEYEXPRS` of
    them a member (every id on a host), let go of when the member leaves, over rows the members share:
    one peer's, or `KEPT_MEMBER_KEYEXPRS` for each member where that is more and the session's
    `multicast-declarations` policy is on; a session whose policy is off, the default, reserves one
    peer's for the whole group. The policy is fixed at the open, so a session never changes between
    the two. A `listen` that names a group
    joins it, on either engine, in a build with `multicast-transport`, and is refused as an
    unknown locator scheme in one without it.
  - `open_on_coop` hands the config's `listen` to the engine, with the handshake bound pico's
    `Z_TRANSPORT_ACCEPT_TIMEOUT` and the other bounds upstream's, as the tokio open states them.
    A config with a listen is a peer whatever its `mode`, as pico forces it. A listener is open
    once it is bound. A config that listens and dials opens on its dial and has a face for each
    link, and the one face for each remote zid is L5's.
  - The pico tests that reach the tokio engine's own types (a runtime of their own, a
    `wz-capi-core` session as the far end) name `engine-tokio` beside `peer`; the rest are the
    ABI's alone and now run on either engine. On the cooperative one they found what no test of
    the engine alone had: two sessions of one program, one that sends more than its socket holds
    and one that listens, **waited on each other for good**. The runtime's host lock was one lock
    of the process, held through the session's transmit queue while its bytes were written, and
    a write on a full socket waits for the peer's read task, which needed the same lock. On a host
    each value the runtime lends the session now has a lock of its own (`HostMutex`, entered and
    left out of line, as the process section is), so a wait inside one stops what uses that value
    and nothing else (`cs::tests::a_wait_inside_one_cell_does_not_stop_another_cell_or_the_section`).
    The runtime's own cells (timers, tasks, joins) do no I/O and stay on the process's section; an
    MCU image is unchanged. Every cooperative case of the size gate read about 4,000 bytes less.
  - One test of the oversize put asserted the tokio sender's refusal as if it were the ABI's. A
    cooperative put of any size returns `Z_OK`, as zenoh-pico's does (its sender fragments a
    message of any size), so the assertion is the tokio engine's and the session's recovery is
    both engines'.

  The proof: the pico suite on the cooperative peer (79 tests with the client's planes, 92 with
  every plane), Layer C1co with a cooperative listener as well as the tokio one (each engine's
  client, with the answering end and without it, and the advanced plane, against each listener),
  the size case `pico-peer-coop` (1,057,120 bytes on pc2, 2.54 times the same pico; the gate
  requires the listening role in it and forbids it in the eight client cases), and the interop
  against the real zenoh-pico: upstream's own `z_pub`, `z_sub` and `z_get` dial the
  `hold_a_listener` node of each engine (`wz-integration-tests`'
  `pico_dials_a_wz_listener`, three tests, in Layer C1co), so the cooperative acceptor's
  handshake, what it receives and what it publishes and its answer to a query are read by a
  foreign implementation.
  A foreign pico that LISTENS for a wz session to dial, which this step left open, is held by
  `wz_pico_abi_dials_a_pico_listener.rs` (Layer C1co): the `dial_a_listener` example of
  `wz-capi-pico`, built for each engine, dials upstream's `z_sub`, `z_pub` and `z_queryable`
  run as `-m peer -l`, so the handshake the dial role writes and accepts is read by the real
  pico. A put reaches the listener's subscriber, the listener's put reaches the dialer's, and a
  get is answered and ends with the Final; all three pass on both engines (pc2). It dials in
  client mode; a wz peer that dials a pico peer (`mode=peer` with `connect`) is not held.
  The drop-in legs of Layer E (upstream's C programs compiled against the cooperative cdylib)
  are held: `pico_c_examples_on_wz_capi_dropin.rs` links a build of `wz-capi-pico` of its own for
  each header arm (`WZ_PICO_ENGINE=coop`; the arm's features are read off its config.h and the
  engine is changed by `wz_config.py --engine coop`, which leaves out every feature that selects
  the tokio engine, into `target/wz-capi-pico-<arm>-coop`), and 30 programs pass against the real
  zenoh-pico on pc2, the three programs of the single-threaded and the default arm among them
  (the single-threaded arm is the one a cooperative engine is natively: its programs step the
  session with `zp_read`). What is left out belongs to the engine and is named: the two TLS
  programs (a build with `tls/` selects the tokio engine by its own feature, as the engine
  selection above says), the six that need a zenohd (the sweep skips them too), and
  `header_arms`, the positive control of the header trees, which no engine changes. Five of the
  six that need a zenohd run in Layer Z against the cooperative library (they pass on pc2); the
  sixth, the scouting legs in a network namespace, has its own probe and runs against the tokio
  library only, because the machine this was developed on cannot build a namespace to read it
  on. The raw-Ethernet arm selects the tokio engine through its own feature, so it has no
  cooperative build; the multicast arms, `multicast-declarations` among them, build on either
  engine.
- **L5. Both roles at once. Done.** A peer that listens and dials holds the dial role's face and
  the accepted ones in one table, and one face for each remote zid, as zenoh's transport manager
  keeps one transport for each and the tokio registry keeps one face (`SharedSession::face_up`).
  Since 2026-11-03 the decision is made IN the link's handshake, not after it: every link takes a
  lease on the engine's `LinkRegistry` before the handshake runs (`open_wire`), and the
  handshake asks it when the remote's zid is known (the acceptor at the OpenSyn, the initiator at
  the InitAck and again before it takes the OpenAck). The first version decided when a handshake
  completed (`Core::admission`, a face swap), which let a link come up, declare, and be closed
  when its rival came up: the declarations that crossed it were retracted and replayed. It is the
  `listen` feature's: a build that does not listen has the dial role's face (and the faces
  attached to it), which nothing there can reach twice, and read 5,000 to 8,000 bytes more when
  the rule was in it. Each decision of the step:
  - A link that is a second to a node the session holds is closed with the reason `MaxLinks`
    (what zenoh names it) before it has a face. The link gives its session nothing between its
    handshake and the face being brought up (`admission_gate`, which wraps each link of a session
    that listens): the frames the peer sent after the handshake wait in the link and are read in
    order once the face is up, so the watchers hear the face before what its link carried.
  - An established link keeps its place (BGP, RFC 4271 section 6.8). Two links still in their
    handshake that went the same way are the first reservation and the one after. Two that went
    opposite ways are two nodes that dialled each other at once, which "the first up" decides
    differently at the two ends. The link kept is the one the node with the lower zid dialled,
    which both ends compute from the two zids alone, so it holds whichever completes first; the
    other is superseded and its initiator closes it before it takes the OpenAck.
  - The dial role's face is never removed, so a refusal leaves it standing by (`Link::Held`) and
    not dialled: it would be refused at every redial, the handshake paid each time. It is
    dialled again, at once, when no other face reaches the node (`Core::node_is_held`, read from
    the face table at each step, so a link that dies in its handshake frees the node as well). An
    open of a session that listens and dials is released by the dial's link or by its being
    held.
  - The table and its rule are `wz-session-core`'s (`link_admission::LinkBook`, and
    `LinkRegistry` over the runtime's own mutex); the tokio nodes' registry is the same table.
  - The rule is one pure function, `wz_session_core::link_admission::judge_second_link` (the
    directions of the held and the new link and the two zids, answering refuse or replace), and
    the face table calls it. It is there and not in the engine so that a second engine deciding
    the question decides it alike: the question is asked at both ends of a link, and the two
    answers must name one link. Its tests run both ends over every order the links can complete
    in and require the same link kept.
  - The tokio engine's registry (`wz-capi-core`, which the pico and the zenoh-c ABIs run on) calls
    it too. `SharedSession::face_up` is told whether the face is the dial role's, decides by
    `admission_of` (a pure function, with its own tests: same direction refuses, opposite
    directions keep the lower zid's link, the node matched by id and not by spelling), and on a
    replacement sends `Close(MaxLinks)` to the held link and removes its face before the new one
    is admitted. The accept loop's question `holds_peer` is answered by
    `refuses_inbound_from`, so an inbound link the lower zid dialled is not dropped before the
    registry can decide it. The two ABIs' engines therefore keep one link alike when two nodes
    dial each other, and the zenoh-c differential against the real library (two peers that dial
    each other keep one link, wz with wz and either way with libzenohc) still passes.
  - The AP node's own peers (the face loop of `wz-runtime-tokio` with a `RouterForwarder`, whose
    graph is keyed on the zid) keep one link by the same rule, resolved in the loop as a
    COLLISION and not as a refusal, which is what BGP (RFC 4271 section 6.8) and Erlang's
    distribution handshake do: compare the identifiers both ends read alike and keep the
    connection the lower one opened. Two things the loop had to get right that a comparison does
    not say. The held face is asked to close with `MAX_LINKS` (`close_for_replacement`, the three
    steps `close_for_capacity` takes) and the winner is PARKED, not admitted, until that face has
    left the loop, the forwarder and the observers, because the graph keys a link on the zid and
    a face still leaving would remove the link of the one that replaced it; the winner is then
    admitted through the door a new link comes in by, so it meets the bounds, the region rules and
    the peers' machines at that moment. And a third link to the node while a replacement is under
    way is refused, since the node is held by no face that stays. The state is
    `wz_runtime_tokio::link_collision` (two small tables, no sockets, tested over every order two
    ends complete their links in); the forwarder answers the rule
    (`FaceForwarder::judge_second_link`) and closes by id (`close_face`, through the registry that
    holds every session's close handle), and a forwarder with neither keeps the first up, so the
    other forwarders are unchanged. One link of an aggregated session is not replaced. Two
    nodes that dial each other at once are judged on the cooperative engine, over the
    simulated world:
    `tests::one_face::two_nodes_that_dial_each_other_at_once_keep_one_link`.
    A cooperative listener refuses the second of two clients of one zid, as zenoh does; the
    routers of a test are given zids of their own for it (`tests::face_table`).

  The proof: `tests::one_face::`, three tests of the engine against itself over loopback. Two
  nodes dial each other from one barrier twelve times, the lower zid being the first node's in
  the even rounds and the second's in the odd ones, and each ends holding one face that it keeps
  and that carries what each puts; a second dial to a node held is refused with one face at each
  end; a node whose dial role stands by for a held node reaches it again when that node has gone
  and come back. The gate has its own test on two sessions over the in-memory network and one
  thread: the handshake completes through it, a put sent the moment after waits in the link, and
  is delivered once after the admission; with the gate shut off the test fails. A test over
  loopback sockets could not make that window (the acceptor decides before its peer's first frame
  can arrive, and a dialler's window depends on the order two threads read), which is why the
  proof is not there. Through the pico ABI, `mutual_dial.rs` holds the same rule on both engines:
  a plain listener goes, the session that dialled it redials its port, and a node of a new zid
  takes the port and dials the session in the same breath, so the two are each other's dialler;
  each ends with one transport naming the other, and what each puts reaches the other. Two
  `z_open`s cannot be released at one moment to dial each other (an open that dials a port nothing
  listens on fails after one attempt, as pico's does), which is why the race is reached by a
  restart. The two dials are answered at every number of turns from each other within a handshake, each
  message under way for one, so both ends judge the two links in each order there is. With the
  cooperative engine's rule shut off the test fails, and so it does with a rule by which each end
  keeps the link the other closes: a second dial shows the pair closed both. It reads pico's
  `Z_CONFIG_SESSION_ZID_KEY` (a UUID, its bytes in the order written, read as `_z_uuid_to_bytes`
  reads it; a text that is not one fails the open), so the test states the zids and the restarted
  node's is lower on half of the rounds and higher on half, each engine deciding both ways, and the
  refusal arm and the replace arm are not left to a draw. Not done: a cooperative node against a
  tokio peer that races it (the two keep different rules, and a race can close both links until the
  next redial).

- **L6. `tls/`, both roles. Designed; T1 to T5 built.** pico's `tls/` and zenohd's are TLS with a CA
  chain, and the cooperative engine has no such link; a build with `tls/` selects the tokio
  engine (rustls) by its own feature. What stands in the way is not a missing composition, which
  the first reading of the tree suggests (`wz-tls-mbedtls` already is a `StreamSocket` and a
  `StreamDial` over another one, so the stream link runs over it unchanged), but a different
  notion of who the peer is.
  - What exists, read from the tree. `wz-tls-mbedtls` is TLS 1.3 only with one suite
    (`MBEDTLS_SSL_CIPHERSUITES` is AES-128-GCM-SHA256), both roles, over an identity the device
    generates (a self-signed P-256 certificate) and accepts a peer by the zid of that peer's key,
    never by a chain: `wz_tls.c` sets `MBEDTLS_SSL_VERIFY_OPTIONAL` and `mbedtls_ssl_set_hostname(
    NULL)`, because "no chain is the verdict here" (decision D1 of
    `docs/session-lifecycle-intent.md`). Its configuration has no PEM reader. That is the right
    identity between wz nodes of the fixed-memory profile, and it is not what a real zenoh peer
    speaks.
  - What a pico `tls/` is, read from the ABI that already resolves it for the tokio engine
    (`wz-capi-pico/src/config.rs`, the keys `Z_CONFIG_TLS_*`): the dial verifies the server's
    chain against the root bundle (a path or inline base64, the same PEM bytes either way),
    `ENABLE_MTLS` makes the dialer present a certificate chain and key and the listener require
    one, and the host name is checked only when `VERIFY_NAME_ON_CONNECT` is `true` (pico's
    default is `false`, and its stock examples depend on it).
  - Decision. The trust policy is a parameter of the secure channel and not a second channel:
    `Pinned` (D1, what exists) and `Chain` (roots, whether the name is checked, and the chain and
    key the end presents, all PEM). One state machine, one arena, two answers to "who is this";
    a session opened under one never accepts what the other would, and `Pinned` stays the
    default so the kit's image is byte for byte what it is. The alternative that was weighed and
    refused is the rustls provider in the cooperative engine (a std host could link it): it
    works, and it makes the cooperative engine's TLS a different stack on each target, so the
    MCU line would still have none and the tokio engine's would not be shared.
  - Structure. The seam is the one that exists, `StreamDial`: a provider that wraps another
    dial. The engine takes a neutral `TlsConfig` of PEM bytes in `CoopConfig`, as it takes the
    zid; resolving pico's keys into those bytes (path or base64) is pico's knowledge and moves
    out of the tokio-only `resolve_tls_config` to where both engines read it, so the tokio engine
    builds its `CapiTlsConfig` from the same bytes. A build chooses its TLS provider by a
    feature (`tls` stays rustls on the tokio engine; `tls-mbedtls` with `engine-coop` is this
    one), and the engine-selection rule is that a `tls/` build selects the tokio engine unless
    it names the provider.
  - Steps, each proved alone. T1: the `Chain` policy in `wz-tls-mbedtls` (the Mbed TLS
    configuration gains the PEM and base64 readers and the signature algorithms a real chain
    uses; `wz_tls.c` gains the chain, key and root readers and the verify mode), proved against
    a certificate authority's chain generated in the test, with the wrong root, an expired
    certificate and a wrong name each refused, and the arena's peak read for it. T2: the dial and
    the accept over `StreamDial`, proved by two ends of the channel in one process. T3: the
    engine's `tls/` link, dial then listen, proved as `tcp/` was (a session over it, then two
    faces over it). T4: the ABI, one resolution of pico's keys for both engines, and the engine
    selection; proved by the pico drop-in's TLS programs on the cooperative engine against the
    real library, which are the two programs the cooperative sweep now leaves out. T5: zenohd,
    whose TLS is rustls, against the cooperative engine in Layer Z, in both roles.
  - T1, built (`crates/wz-tls-mbedtls`, `tests/chain_trust.rs`, 11 tests against rustls 0.23 and
    a certificate authority generated by rcgen). `Identity::from_pem` reads a chain and its key
    and refuses a key that is not the first certificate's where it is read; `Trust::roots` holds
    the roots; `Session::open_chain` is the second answer to "who is the peer". A client verifies
    the server against the roots, with the name checked only when one is given (an address
    literal against the IP SAN) and none when it is not, which is pico's default; a client
    presents a chain only if it has one; a server asks for a client chain only when it was given
    roots (mutual TLS). Each refusal is proved alone: a wrong root, a wrong name, an expired and
    a not-yet-valid certificate, a client without a certificate under mutual TLS, and a client
    chain the roots do not vouch for. The clock is settled by what the library is: it is built
    without `MBEDTLS_HAVE_TIME_DATE`, so it checks no date, and the caller states the time
    (`Trust::roots(.., Some(now))`) that a verify hook holds every certificate of the chain to;
    a device with no clock passes `None` and no date is a verdict. The chain client's arena peak
    is 26,656 bytes (a two-link chain with a name check), held by the test at 32 KiB. The Mbed TLS
    configuration gained the PEM and base64 readers only; the key and signature types stay
    P-256 and ECDSA over SHA-256, to be widened by what T4 and T5 read in real pico and zenohd
    certificates, not by a guess. The Zephyr images compile the same `wz_tls.c`; their Kconfig
    selects the key reader through the X.509 core, and they have no PEM reader, so a PEM that
    reaches them is refused, not misread.
  - T2, built (`wz-tls-mbedtls/src/stream.rs`, `tests/stream_policy.rs`, 9 tests; 25 in the
    crate). `TlsDial::chain(inner, ChainTrust { identity, roots, mutual, verify_name })` is the
    chain dial beside `TlsDial::new` (pinned), and the same value listens once it has an
    `AcceptBudget`: `StreamDial::listen` wraps the platform's listener in a `TlsListener`
    (`TlsDial::listener` does the same for the slot profile, which has no box). Decisions the
    code states: (1) a chain stream reports the zid of the key the peer proved as a pinned one does
    (`peer_credential_zid`), and the session takes the zid the peer states either way: a peer that
    states its key's zid is verified, and a router whose zid is its own is a claim the chain let
    in.
    (2) The name a stream dial has is the address, so `verify_name` matches the dialled address
    against the certificate's IP SAN; a hostname locator is the engine's to resolve in T3 and
    T4, not guessed here. (3) A mutual policy missing its identity or its roots is
    `Unsupported` and never connects, not a plain TLS end. (4) The listener's accept never blocks
    on the network: one inbound handshake runs at a time (the arena holds one inbound session,
    and a connection behind it waits in the platform's queue), each accept advances it, and a
    handshake that outlasts the deploy's clock budget, fails, or comes from a peer that is not
    TLS or not trusted is dropped without being the listener's failure. Proved against rustls
    on a thread of its own for each role, because the arena has no lock and cannot serve two
    threads; the two ends of the channel meeting on one thread is the engine's test (T3). The
    coop crate gained one blanket impl (`StreamListen for Box<L>`) so a provider can wrap the
    listener a dial hands back.
  - T3, built (`wz-runtime-coop/src/ip_stack.rs`, `wz-tls-mbedtls/tests/engine_tls.rs`, 4
    tests; 29 in the crate). The engine needed no change: it takes a `tls/` endpoint already
    (`parse_endpoint`) and is generic over `SessionLinks`. What was missing was the stack:
    `IpLinks::open_listener` answered a `tls/` locator as unsupported; it now opens the secure
    channel's listener (`IpTlsListener`, the `tls/` twin of `IpListener`), and the slot profile's
    acceptor is untouched because the engine is the heap profile's. Proved as `tcp/` was, with
    the engine as both ends over loopback, each stepped by its read task: a session over a
    chain-verified `tls/` link with a put each way; under mutual TLS a listener holds a face for
    each vouched client and none for a stranger's; a client that does not trust the listener's
    root never opens and does not wedge the port; and a pinned link carries a session whose zid
    is its key's. Two decisions. (1) Two engines on two threads reach one library whose arena and
    key store are process-wide state with no lock, so a `host-lock` feature puts one mutex around
    every call into the C side (`ffi::locked_calls` makes each declaration both the foreign
    function and its locked wrapper, so a call added cannot skip the lock); an image that runs one
    thread leaves it off. It is never held across a wait between calls. This also makes a C
    program's read task beside its own thread safe, which T4 meets. (2) The pinned zid binding
    is not a refusal at the handshake: the session reports it (`peer_identity_verified`) for the
    lifecycle verbs, and the engine's port does not expose it, so T3 asserts what the engine can
    show, not a refusal that does not exist.
  - T4, built (the ABI, then the real pico's TLS programs, below it). Four moves, each
    proved alone. (1) The PEM that a `Z_CONFIG_TLS_*` key names, from a path or a base64 token, is
    read by one crate, `wz-tls-pem`, that the tokio engine re-exports at its old paths and the pico
    ABI calls directly: the edge that holds the key spellings resolves them once, and an engine
    carries no key-encoding knowledge. (It is not `wz-host-net`, whose charter is the network.)
    (2) The resolved material, `CapiTlsConfig`, is the port's value and `wz-capi-core` re-exports
    it; the rule that a client pair is whole or absent is the port's, and core wraps it for rustls.
    (3) `wz-capi-coop`'s `tls-mbedtls` feature gives `tls::HostTls`, the dial and the listen of a
    host stack made from that material. The channel was built for an image, and a host program that
    opens sessions over its life has none of what an image fixes, so the provider settles three
    things: the library starts on an arena of its own on first use (4 MiB, reserved and untouched
    until used, not yet measured against a count of sessions); an identity and a set of roots are
    made once for each distinct PEM and lent for the program; and the time of each dial and accept
    is stated to the roots (`Trust::set_now`, new in this step), so a certificate that lapsed while
    the program ran is refused at the next handshake. A pico program dials with its `connect_*`
    pair and listens with its `listen_*` pair, and the channel's policy holds one identity, so the
    value holds a dial for each role. (4) pico's `tls-mbedtls` feature resolves the keys, gives the
    stack `HostTls` and selects the cooperative engine. Features add and the engines add with them
    (`engine-tokio` on is the tokio engine, as `engine-coop` beside it always was), so the choice
    is not a `compile_error!`: that was tried, and it broke `--all-features` and the gates built on
    it. What proves it: `tests/tls_provider.rs` (8, the provider against itself, among them that a
    dial states the time, which fails when the call is removed) and `tests/system/files/tls_coop_roundtrip.rs`
    (2, through the exported `z_*` symbols: a put each way over `tls/`, and a dial that trusts
    another certificate does not open; both fail when the stack is built without the link).
  - T4, the real programs (Layer E: upstream's `z_pub_tls` and `z_sub_tls` against the
    cooperative engine, the two legs the lane skipped by name while the engine had no `tls/`
    link). Measured, in this order. (1) The certificates those examples carry are RSA-2048: a
    minica root, an end certificate signed `sha256WithRSAEncryption`, its key a PKCS#1 `RSA
    PRIVATE KEY`. The channel's Mbed TLS built P-256 and ECDSA only, so both legs failed in
    `z_open` at once, which the example reports as "Unable to open session!" and nothing more.
    (2) The crate's `rsa` feature gives the host RSA keys, RSA signatures read to verify a chain
    and RSA-PSS, and a public-key buffer of 600 bytes in place of 160 (an RSA-2048 key is 294).
    It is the host's: the kit image configures the channel by Kconfig and never sets it, so the
    kit is what it was; `wz-capi-coop`'s `tls-mbedtls` turns it on. (3) With that, both legs
    failed again, now in the handshake, and the zenoh-pico example said as little. OpenSSL, run
    against the same chain in both directions, named it: the cooperative engine dialling got `no
    suitable signature algorithm` and accepting ended with alert 40. TLS 1.3 signs a handshake
    with an RSA key by RSA-PSS, and the TLS layer of Mbed TLS puts `rsa_pss_rsae_sha256` in its
    signature algorithms only when `MBEDTLS_X509_RSASSA_PSS_SUPPORT` is defined, which the
    crypto side's `PSA_WANT_ALG_RSA_PSS` does not do; that macro in turn is refused by Mbed TLS's
    own configuration check without `PSA_WANT_ALG_RSA_OAEP`, which the channel does not use and
    now carries for that reason. (4) After it OpenSSL negotiated TLSv1.3 with
    `TLS_AES_128_GCM_SHA256` and verified the chain both ways, and the two legs pass (`2 passed`).
    The lane's count is 32 and its library is built with `tls-mbedtls`, in Layer E and in Layer
    Z, which build the same artifact path.
  - T5, built (zenohd v1.10.2, the pin, against the engine in Layer Z, in both roles). Three legs
    of `pico_c_examples_on_wz_capi_dropin.rs`, each run on the tokio engine and on the cooperative
    one: upstream's `z_sub_tls` on wz DIALS a zenohd `tls/` listener and hears what a real pico
    `z_pub` put through the router's `tcp/` listener; upstream's `z_sub_tls` on wz ACCEPTS a
    zenohd that dials it, and hears the same; and, as the control, the plain-`tcp/` twin of the
    first. zenohd's rustls presents the examples' RSA-2048 chain (zenoh's own test certificates)
    and verifies the one wz presents, so this is the first foreign TLS stack that is not Mbed
    TLS against the channel. Measured: the accepting end first ran as the PUBLISHER and that leg
    failed on the tokio engine too, so it was not the channel's; the accepting program is the
    subscriber, as in `wz_tls_acceptor_zenohd_interop`. On the cooperative engine all three
    legs failed, the plain `tcp/` control included, with the handshake of the `tls/` ones done
    (the program opened and declared): the channel was not at fault, and the control said so.
    zenohd's own log showed the subscription registered and the sample routed to the face of the
    cooperative client (`dst.has_subscriber=true`), so the sample was lost after it arrived. A
    router names a subscriber's key in what it sends by an id the subscriber declared to it
    (the receiver's id space, `M=0`), and the tokio engine installs the link's own declarations
    as that space when it makes the session (R311y739); the cooperative engine installed none,
    so it dropped every such sample. A peer publisher names its own aliases (the sender's space)
    and was heard all along, which is why the engine's earlier legs never met it. The engine now
    installs, for each link it opens (a redialled one included), that link's `actions` as the
    face's own id space (`LinkOwnSpace`). What holds it: `tests::a_sample_naming_an_id_the_session_declared_is_resolved_and_delivered`
    (a router stand-in pushes a sample naming an id the engine declared; the literal-key push to
    the same subscriber is the control), which times out waiting for the sample when the space
    resolves nothing, and the three legs, which passed after it and failed before. Not covered:
    a router the engine is a peer of rather than a client, and the publisher direction through a
    router over `tls/` (the legs here carry a sample TO wz); that direction was measured after T5
    and is not the channel's, see the next bullet.
  - The publisher that a router dials, measured. A program that listens as a peer and declares a
    publisher, a real zenohd that dials it (`-e`), and a real pico `z_sub` client behind zenohd:
    zenoh's own `z_pub` (Rust, a peer) delivers in 2.5 s, and the router's log shows why: the peer
    sends `Interest(CurrentFuture, keyexprs+subscribers)` for its publisher's key as soon as the
    link is up (`declare_publisher_inner` sends it, and the peer hat repeats it to a new face,
    `repropagate_interests`), and the router answers by propagating the client's subscriber to it. The pico `z_pub`
    and the drop-in `z_pub` on wz do not deliver, and the router's log shows neither the Interest
    nor a Push from them. That is pico's rule and the drop-in keeps it: a pico peer asks only
    while it holds a router as a peer at the time it declares (`_z_add_interest`; the drop-in's
    `interest_form` in `write_filter.rs`), and the publisher here declares before the router has
    dialed. So the arrangement is not a defect of wz's channel or of the drop-in's parity, it is
    the upstream pico's limit; no test pins it, because a test of "nothing is delivered" would hold
    wz to pico where wz may do better. And wz may: the same arrangement with wz's own session API
    (`wz_zenoh`, a peer that listens and declares a publisher, zenohd dialing it after, an
    upstream client subscribed behind the router, the publisher putting every 250 ms for 12 s)
    delivered 47 samples to the client, as the upstream crate's peer did in the same run (47). The
    measurement ran from a scratch test in `conformance/differential` and was not kept: that
    lane's block in `scripts/run-ci.sh` (Layer E18) states no zenohd prerequisite and declines
    nothing for want of one, so pinning it needs a lane that checks for the router first.
  - Whether TLS 1.3 alone suffices, measured. A client that offers 1.2 only (OpenSSL 3.0
    `s_client -tls1_2`) is refused with the `protocol_version` alert (70) and the listener sees
    nothing to accept. Against upstream's examples as built here (Mbed TLS 3.6.4 with 1.2 and 1.3
    both on) the legs negotiate 1.3, and zenohd's rustls speaks it. A pico built on an Mbed TLS
    with no 1.3 (2.28, or a board's) is such a client and cannot open a `tls/` link to wz; wz has
    no 1.2 in its fixed-memory configuration (`wz_tls_mbedtls_config.h`), and none is planned.
  - The arena against a count of sessions, measured on a host (a listener holding sessions from
    OpenSSL clients, an RSA-2048 certificate): about 20 KB of arena for a held server session,
    198 sessions in the 4 MiB (4,040,772 B at the last), and the next handshake dropped. A host's
    send buffer has since grown from 1,500 bytes to 16,383, so that it holds a chain of RSA
    certificates (`MBEDTLS_SSL_OUT_CONTENT_LEN`), and a session holds about 36 KB
    (`tests/tls_sessions.rs`: 1,766,411 B for the 48 of 24 connections), so the arena has room for
    about 114. The first
    count was not reachable before this measurement: an established session holds four of the
    keys PSA Crypto keeps in a store of 32 by default, so a listener held 7 sessions and dropped
    the eighth handshake with 4 MiB unused. The store now takes its slots from the arena as keys
    are made (`MBEDTLS_PSA_KEY_STORE_DYNAMIC` in `wz_tls_crypto_config.h`; the kit image
    configures its store by Kconfig and is untouched), and
    `tests/tls_sessions.rs` holds 24 connections with both ends in one process (it holds 2 of 24
    without the setting).
  - The clock, read: the examples' certificates are valid from March 2023 to March 2123, so no
    leg here depends on a date. How pico settles a certificate's dates, read in
    `src/link/transport/upper/tls_stream.c`: the handshake's verify result is refused unless
    every set flag is one it ignores, and the only flags ignored are a name mismatch on a dial
    that did not ask for the name check (lines 468-471) and a skipped verification on a listener
    without mutual TLS (lines 621-625). An expired or not-yet-valid certificate is therefore
    refused, as Mbed TLS reports it (`BADCERT_EXPIRED`, set only under `MBEDTLS_HAVE_TIME_DATE`,
    `vendor/mbedtls/library/x509_crt.c:2536-2539`), provided the platform's Mbed TLS has a wall
    clock to check against; a build without one checks no date. The provider states the host's wall time at each
    dial and a lapsed certificate is refused (`tests/tls_provider.rs`), so the two agree on a
    host. That a pico board without a clock accepts a lapsed certificate is a property of its
    platform, not of the link, and the provider has no such mode.
  - A key written as PKCS#8 (`BEGIN PRIVATE KEY`, what OpenSSL 3 writes by default) with an RSA
    key in it was refused by `Identity::from_pem` with PSA's invalid-argument code (-135), while
    the same key as PKCS#1 (`BEGIN RSA PRIVATE KEY`, what the examples carry) opened. The pinned
    Mbed TLS reads a PKCS#8 RSA key without setting its public half (its PKCS#1 branches do
    set it), so the pair check refused it. The channel now writes every RSA key out as PKCS#1 and
    reads it back once at load (`pk_complete_public`, under `rsa`); `tests/rsa_key_forms.rs`
    opens both forms of one key and checks that each names the zid of the key's public half.
    Elliptic-curve keys in PKCS#8 were never affected.
  - A handshake the listener ends without a stream (a failed handshake, a peer the policy did
    not accept, a stall past the accept budget) was seen by the caller of `accept` only as
    nothing to accept. `TlsListener::dropped` counts them (an arena with no room for the session
    itself, which `accept` answers with an error, is counted too) and `TlsListener::last_drop`
    names the channel's error of the latest drop, `None` for a stall. An arena that ran out was
    measured to be `OutOfMemory` (`wz-tls-mbedtls/tests/arena_exhaustion.rs`: 11 sessions held in
    the tests' 256 KiB, the next dropped). A key store with no free slot was first READ to give
    PSA's insufficient-memory code and then MEASURED not to (`tests/key_store_exhaustion.rs`, an
    arena of 64 MiB so the store runs out first): 255 sessions held, the 256th handshake dropped
    with the arena at 5.0 MB of 64 MiB, and Mbed TLS's error was `Code(-0x6E00)`, its generic
    handshake failure, which a refused peer gives as well. The code alone could not name the
    store, so the channel now asks it: when a handshake fails with that code,
    `wz_tls_session_handshake` reads `mbedtls_psa_get_stats` and, with no empty slot, returns
    PSA's insufficient-memory code (`key_store_is_full`, `csrc/wz_tls.c`), which is
    `OutOfMemory`. A refused peer arriving while the store is exactly full is named the same,
    which is the retry-later answer too. The event log reports both as `NO_ROOM`. In the kit's
    client image (`zephyr-client-fixed-tls`) the check costs 148 bytes of text
    (`mbedtls_psa_get_stats` 112, `wz_tls_session_handshake` 96 to 132); that image built with the
    check. The client image's text is 262,832 in that tree against 256,552 in the earlier builds
    of this step, and the admin image (`zephyr-admin-fixed-tls`) measures 338,092 against its
    committed 324,892, which the text gate refuses; the growth is in `wz_session_core`,
    `wz_codecs` and `sce_forge_runtime`, not in the channel, and is open (those earlier builds
    had `vendor/sce` checked out at an older commit than the recorded pin).
  - A C program reads them through the node's event log, not a new door. The host provider holds
    the typed listener (`TlsDial::listen_counted`) and, in a build with `event-ring`, writes one
    library event per drop: source `ZEXT_EVENT_SOURCE_TLS_HANDSHAKE_DROPPED` (0xFF01), level
    255, two integers: why (`ZEXT_EVENT_TLS_DROP_STALLED`, `_NO_ROOM` or `_OTHER`) and the
    channel's own code. `tests/system/tls_handshake_drop_event.rs` (lane `C1co tls handshake drop
    event`, 2 passed guarded) holds two of the three words through the ABI and reads the event
    back through `zext_event_read`: a connection that is not TLS is `OTHER` with the channel's
    code, and a connection that is made and says nothing is `STALLED` with the code 0 once the
    accept budget (`PICO_ACCEPT_TIMEOUT_MS`, 1000 ms) passes on the time the test moves. With the
    telling switched off the first fails for want of the event, and with the stalled word made
    another the second fails (`left: 2, right: 0`), both measured. `NO_ROOM` is held by the
    channel's tests (`arena_exhaustion`), not by an ABI one: the provider's arena is 4 MiB, and
    more than a hundred held sessions fill it, so an ABI test would need as many
    client connections held at once, for a mapping those tests already hold below the provider.
  - The Zephyr kit images. The first cut of this step did not reach them; this one does: an image
    compiles `csrc/wz_tls.c` and `src/stream.rs` itself. The C side gained code only under
    `rsa`, which the image never sets, so its object is what it was; the Rust side gained two
    fields of a listener (a counter and the last error, about eight bytes of RAM). Built with
    `scripts/kit-lane.sh build` (what Layer Qzk runs), west on the development host, whose
    `~/zephyrproject` and SDK are the only ones among the build hosts that were checked (pc2 and
    pc3 have none): `zephyr-client-fixed-tls` built (text 256,552 B, padded image sha256
    0eb61ee1...; it has no stack-gate row yet) and `zephyr-admin-fixed-tls` built and held by
    both gates (stack chain 35,312 B against a 47,104 B stack; text 326,208 B against the
    committed 326,088 B, within the 1,024 B the gate allows). The text over the committed row
    was 96 B in a build made before the listener counted a session that could not start and
    wrote `last_drop` on every drop, and 120 B in this one, so those two changes cost 24 B; the
    96 B before them are not attributed to this step, since no image was built from the commit
    before it. Nothing was flashed or booted.

### What is decided and what is open

Decided: one registration table and per-face tables (D9); the dial role keeps a fixed face id
and the accepted faces take ids beneath it, as `wz-capi-core`'s do; a sample that arrives from
two faces is delivered twice, as a peer that forwards would deliver it twice in zenoh-pico; the
engine's one session lock stays, and a face's callbacks still run outside it (D8).

Decided by L2: each face has a replay cursor of its own (so a new face is told the session's
declarations at the pace the session states, whatever the other faces have been told); the dial
role's tables are emptied when its link is lost and it keeps its face, an accepted face is removed
with its link; a get is one leg for each face and one for the session's own queryables.

Decided by L3: `read` waits on every link and port together (a multiplexed wait, with the
bounded look kept for a stack that cannot); the bounds of an accept are the config's.

Decided by L5: a session that listens holds one face for each remote zid; of two links to one
node, the first up is kept, and of two that went opposite ways the one the lower zid dialled; the
dial role's face stands by when its node is held.

Open, to be settled by the step that meets it and not before: what a liveliness subscriber's
history is when two faces hold the same token key (L2 hands it every face's tokens, and each
face's loss deletes its own); UDP faces by source address; `tls/` on the cooperative engine
(designed as L6: a `Chain` trust policy beside `Pinned`, built by the steps T1 to T5, which are all built).
