# The codec catalog on the cooperative engine

Status: in progress, 2026-12-26.

Where the codec catalog's switches (Layer F) land once the tokio engine goes. Subject B (section 3)
is taken; steps 1 to 4 of section 4 are built (the facade's `runtime-coop-host`, the query,
liveliness and scouting forwards, and the engine's `push` and `declare`), steps 5 and 6 are open. `crates/wz/Cargo.toml` owns the forwards.

## 1. What is asked

The facade's `runtime-tokio` and its forwards go once nothing names them
(`docs/design/tokio-engine-exit.md`, 3.11, row facade-runtime-tokio). Layer F
(`scripts/measure-codec-footprint.sh`) names them: it measures `wz-footprint-probe`
(`BIN_NAME`, line 59) under `preset-ap-client` (`crates/wz/Cargo.toml:1930`), which starts with
`runtime-tokio`, and under that preset minus each codec and every feature that pulls it. The probe
reaches the tokio session's own surface (`wz::runtime_tokio::session::TokioSession`,
`crates/wz-footprint-probe/src/main.rs`). So the probe moves to the cooperative engine. The move and
the re-read of Layer F's floors and witnesses land in one commit, as `docs/design/footprint-probe.md`
section 4 did for the probe itself.

## 2. What the reading finds

Of the 69 features of `preset-ap-client`, read at `origin/main`:

- 17 forward to no crate (`platform-linux`, `link-frame`, `pubsub-sample`, the `encoding-*`,
  `keyexpr-literal`, `keyexpr-intersect`, `keyexpr-mapping`, `routing-client`, the `time-*`, and the
  four that name another facade feature: `link-batching`, `link-fragment`, `locator-tcp`,
  `locator-udp`);
- 14 forward to `wz-runtime-coop` beside the tokio engine: `transport-batching`,
  `transport-keepalive`, `session-unicast-open`, `session-unicast-accept`, `codec-frame`,
  `codec-keep-alive`, `codec-init-body`, `codec-open-body`, `codec-close`, `keyexpr-includes`,
  `keyexpr-wildcard-single`, `keyexpr-wildcard-double`, `keyexpr-dollar-star`, `scouting-static`;
- 7 forward to the tokio engine and `wz-session-lwip` (the MCU session), none to the host's
  cooperative engine: `transport-fragmentation`, `codec-push`, `codec-response`,
  `codec-response-final`, `pubsub-put`, `query-queryable`, `liveliness-token`;
- 30 forward to the tokio engine alone, `codec-declare`, `codec-request`, `codec-scout`,
  `codec-hello`, every `declare-*`, `query-*` and `liveliness-*` but the two above among them;
- `runtime-tokio` itself.

So 37 of the catalog's switches reach no cooperative engine of a host. Where they would land:

- `wz-capi-coop` has the coarse form of four groups as features of its own: `query` and `queryable`
  (the request, response and final codecs, the queryable declaration and every `query-*`),
  `liveliness` and `liveliness-get` (`declare-token`, the `liveliness-*`), and `scout-datagram`
  and `lookup-walk` (`codec-scout`, `codec-hello`, `scouting-active`).
- The rest are fixed on: `wz-capi-coop` names 27 features of `wz-session-core` in its dependency
  (`crates/wz-capi-coop/Cargo.toml:74`), `codec-push`, `codec-declare`, `transport-fragmentation`,
  `pubsub-put`, `pubsub-delete`, `pubsub-encoding`, `pubsub-timestamp`, `session-matching` and
  `declare-subscriber`, `declare-undeclare`, `declare-keyexpr`, `declare-final`,
  `declare-interest` among them. A build of the engine cannot leave them out, so a lane that
  excludes one measures nothing it removes.
- `wz-zenoh`'s `engine-coop` (`crates/wz-zenoh/Cargo.toml:68`) fixes the engine's `query`,
  `queryable`, `liveliness`, `liveliness-get`, `scout-answer`, `router`, `gossip`,
  `interceptors` and the rest on, as upstream's crate opens a router whatever its features (the
  comment at `:76-79`). A probe over the zenoh API links all of it in every lane.

What survives the move unchanged: the five witnesses of `CODEC_ELISION_WITNESS` (line 626) are
`wz_session_core` symbols, which the cooperative engine links from the same crate. The floors of
`CODEC_DELTA_FLOOR` (line 497) were measured on the tokio engine and are re-read.

## 3. Three subjects

**A. The zenoh API (`wz-zenoh`, `engine-coop`).** The Rust door of 2.1 and 2.3 of the exit note.
Its `engine-coop` is upstream's preset by construction, so for a lane to remove anything the
members it fixes become features of `wz-zenoh` that its `default` and the facade's
`api-compat-rust` name, and the API's entities answer a build without them with a refusal. That is
a change of the T7 lane's crate and of a decision it took, and the baseline links a router.

**B. The engine (`wz-capi-coop` over `wz-runtime-posix`).** The layer that owns the catalog's
bytes: the session core and the engine that calls it. It has a Rust surface of its own
(`Engine::open`, `get`, the declarations, `step_reported`, `crates/wz-capi-coop/src/engine.rs`),
which the zenoh API's cooperative arm and the two C ABIs call. The facade takes it as an optional
dependency; `preset-ap-client`'s engine becomes it; each catalog feature forwards to the engine's
coarse feature where one exists and to a new feature of the engine for each member it fixes today.
The engine's `default`, and the features each C ABI and `wz-zenoh` name, name those members, so
every image the size gates read is the same build (size-verdict 0 on `nostd`, `api`, `pdef`; the C1cs cases
unchanged). No decision of another lane moves.

**C. Retract the fine catalog.** Keep the lanes the engine can honour today (the four coarse
groups and `handshake-only`) and fold the fine switches into them. Least work; the catalog stops
claiming that a host build can leave out its pub/sub or declaration codecs.

## 4. Proposal: B, in this order

1. The query group: the facade's `codec-request`, `codec-response`, `codec-response-final`,
   `declare-queryable`, `query-*` forward to `wz-capi-coop?/query` and `?/queryable`, the
   codecs and the getter's slots to `?/query`, `query-queryable`, `query-reply-err` and
   `declare-queryable` (the answering side) to `?/queryable`, beside a facade feature `runtime-coop-host` that carries the engine on a host.
2. The liveliness group: `declare-token`, `liveliness-token`, `liveliness-subscriber` and
   `liveliness-history` to `?/liveliness`, `liveliness-get` to `?/liveliness-get`.
3. The scouting group: `codec-scout`, `codec-hello` to `?/scout-datagram`, `scouting-active` to
   `?/scout`, `scouting-responder` to `?/scout-answer`. `scouting-autoconnect` stays a label on
   both engines.
4. The members the engine fixes, one feature each, named by every crate that builds the engine
   today; each such commit checks the engine with the feature off. Built as two:
   - `push`: `codec-push`, `pubsub-put`, `pubsub-delete`.
   - `declare`: `codec-declare`, `declare-final`, `declare-keyexpr`, `declare-subscriber`,
     `declare-undeclare`, `declare-interest`. One feature, as the engine's record of what it told
     each peer is one table whatever kinds a build declares. `query`, `queryable`, `liveliness`,
     `group`, `gossip`, `interest-answer` and the features that say how a declaration is told or
     heard name it. A build without it refuses a declared key, an entity, a write filter and a
     matching listener as not built and drops a peer's Declare unread
     (`crates/wz-capi-coop/tests/no_declare.rs`).

   The rest is the floor, in every build of a session. `codec-frame`, `codec-init-body`,
   `codec-open-body` and `codec-close` are the handshake and the envelope of every message.
   `codec-fragment` is `Z_FEATURE_FRAGMENTATION` of `deploy/wz-config.toml`, class `always`: no
   preset turns it off, and Layer F's lane without it measures 0.
5. `session-reconnect`, `keyexpr-canon` and the links, to the engine's retry schedule, its key
   canon and its link kinds.
6. The probe on the engine's surface, `preset-ap-client` without `runtime-tokio`, Layer F's
   `HANDSHAKE_KEEP` without it, and the floors re-read on the probe's first run: one commit. The
   coordinator measures the baseline (`bash scripts/measure-codec-footprint.sh`).

Each step lands alone; a forward added beside the tokio one leaves the tokio build as it is, so no
step waits on the router's swap.

## 5. Why B

The catalog's claim is about bytes the engine and the session core
own; A undoes `wz-zenoh`'s choice to be upstream's preset and measures a baseline with a router in
it; C removes a claim the catalog makes today.

## 6. What this note does not claim

- The counts of section 2 are the manifests' `[features]` read at `origin/main` on 2026-12-12,
  before steps 1 to 3.
- That a facade build that accepts links can leave the Declare out: `session-unicast-accept` names
  the engine's `interest-answer`, and an Interest is answered with declarations. Layer F's lane
  without `codec-declare` removes bytes only from a build that dials.
