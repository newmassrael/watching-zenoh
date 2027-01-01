# The tokio engine's exit from every preset

Status: in progress, read on `origin/main` `cd00a9bd7de`, 2026-12-23. The next section says what holds;
sections 1 to 7 are the plan, whose counts and line numbers were read at the bases they name.

## Status

**T5 or T8.** The router's swap is T5's code read on T8's pool of owners, and the C ABI is on it: `wz-capi-c`
has the cooperative engine alone (`crates/wz-capi-c/Cargo.toml:1150`) and its default holds
`router-node` (`:121`, `:647`). Five of the router's ten cells are read, all won, so nothing read asks
for a T8 design. The other five are open debts (section 6, decision 5) and hold no build: T8 owes their
reading (3.9, row 2), and a design for each cell a reading loses.
The router left on tokio is the demo's (T9).

**Steps.**

| step | state | where |
|---|---|---|
| T0 | done | `deploy/tokio_exit_ratchet.json`, `deploy/engine_swap_perf.json` |
| T1 | done | `crates/wz-open-plan/src/open_plan.rs:1720`, `crates/wz-router-core/src/router_forward.rs:3403`, `crates/wz-router-core/src/interceptor/mod.rs:506`, `crates/wz-storage/src/storage_service.rs:41` |
| T2, T3, T6 | done: neither C ABI depends on the tokio crates | `deploy/tokio_exit_ratchet.json:5-23` |
| T4 | done | `crates/wz-capi-coop/src/endpoint_tails.rs:149`, `:172` |
| T5 | done: the C ABI is on it; five cells are open debts | `crates/wz-capi-c/Cargo.toml:647`, `deploy/engine_swap_perf.json:112` |
| T7 | done: the default is the cooperative engine and there is no other, and no feature of the crate reaches the tokio crates; a build that names no engine refuses each open; `wz-capi-core` is deleted | `crates/wz-zenoh/Cargo.toml:57`, `crates/wz-zenoh/build.rs:87`, `deploy/tokio_exit_ratchet.json:23` |
| T8 | row 1 done, row 2 open | 3.9 |
| T9 | in part: the rows of 3.11; the cooperative peer run carries every flag of the tokio one but `--peer-mode linkstate` | `asked_members` of `crates/wz-ap-demo/src/coop_mesh.rs` |

**Who depends on the tokio crates** (`tokio_exit_ratchet.py --check` passes).

- `wz-runtime-tokio`: `wz` (`crates/wz/Cargo.toml:106`) and `wz-runtime-tokio-test-support`
  (`crates/wz-runtime-tokio-test-support/Cargo.toml:59`).
- The capability model is `deploy/wz-config.toml`. It holds the two ABI crates' manifests edge by edge, and what the Rust API
  turns on of `wz-capi-coop` directly to the declared implications (`straight_engine_findings` in
  `scripts/lib/wz_config.py`). `wz-capi-coop` gets no copy of the graph: about half the capabilities
  are doors of an ABI alone, with no code in the engine, and would be empty features of it.

**Acceptance.**

| criterion | holds | why |
|---|---|---|
| A1 | yes | `wz-capi-core` is deleted |
| A2 | no | two members; the driver crate stands (`crates/wz-driver-tokio`) |
| A3 | but for the unit leg of C1cc | on the cooperative engine the nightly of `d930f3885dd` (run 51663364264) read liveliness 40 of 46 and regions 125 of 126, every other file whole; the 126 of the regions passed by name on 12-26, once a get was asked of a client that keeps a south and a router's trees waited their delay from the change, and `docs/z8-expected.tsv` holds them so, and liveliness at the 46 the nodes that landed since are to give. E18 runs its four files that open a session on that engine (`scripts/run-ci.sh` @ `_runci_leg zenoh-api-session`), and it answers all of them as upstream does. C1cc builds the cooperative library, and its unit leg failed one test in the nightly of `34c7acac1c`, which `bf5bd6da44f` changes; no later run of it is read |
| A4 | the pattern, yes | `TOKIO_ENGINE` is forbidden and required by no case (`scripts/lib/capability_cost_gate.py:760`, `:787`); the budgets are not judged here |
| A5 | yes, five cells open debts | of the Rust API's four cells the one-way latency (ratio 0.1227), the put time (0.276) and the subscriber's peak RSS (0.5275) are won and the delivered fraction ties, which holds no moved build (section 6, decision 5); zenoh-c's client and peer cells and the router's five read ones are won, and the router's other five are debts (section 6, decision 5) |
| A6 | yes | no feature of the three libraries reaches the tokio crates (`deploy/tokio_exit_ratchet.json:14`) |
| A7 | not read on this tree | the Windows C ABI job builds `wz-capi-c`'s default, which is the cooperative engine. On `23e5612545` (run 51463411527) it passes the unit tests (333) and the shared-memory arm (392) and fails 2 of the 116 integration tests it ran, both of `connect_retry_open`, whose facts the simulated world holds since (`deploy/test-sets/removed.toml`). No Platform run reads a later commit |
| A8 | not judged here | it is read row by row, in section 4 |

**The router's cells of A5** (`deploy/engine_swap_perf.json`, cooperative over tokio; heap is won below 1).
The five read are of run 20261212T151641Z, five repetitions, on the tree `af60188f9b`.

| cell | reading | line |
|---|---|---|
| fan-out to 1, throughput | won, 1.0347 [1.031, 1.0503] | `:169` |
| router 8 B, throughput | won, 1.0438 [1.0363, 1.068] | `:187` |
| multi-hop, throughput | won, 2.003 [1.3647, 2.5585] | `:205` |
| core scaling, 1 core | won, 1.4163 [1.2645, 1.4582] | `:223` |
| heap peak | won, 0.3383 [0.3268, 0.3394] | `:295` |
| fan-out to 16, throughput and CPU per message | not measured, a debt | `:133`, `:151` |
| core scaling, 2, 4 and 8 cores | not measured, a debt | `:241`, `:259`, `:277` |

- **The run**: `bx --checks router-engines --source coop=<commit>`, `<commit>` being the tip judged. The base is
  the tokio arm, `c2bb1886281` (`deploy/router-engines.json:3`), the last commit whose router runs on tokio. It
  asks a quiet host of 13 physical cores and reads all ten cells
  (`docs/design/router-on-coop-engine.md:481`); `engine_swap_perf_gate.py --fill` puts them in the table.
- The pool is two owners wide unless the program or `ZENOH_RUNTIME` names a width
  (`crates/wz-capi-coop/src/engine/owners.rs:906`), and the tokio router has two workers unless
  `WZ_CAPI_WORKER_THREADS` does. A core-scaling cell of N cores
  names N to both (`ENGINE_WIDTH_OF_ARM`, `scripts/host-bench/ap_matrix.py`), since it reads what each engine
  makes of N cores; the fan-out cells compare the defaults. The five won cells were read before the pool
  took its width and before the 1-core cell named one, so the run reads them again.
- The committed cooperative arm (`deploy/router-engines.json:4`) is not the tip, so a run names its commit.

**What is left, in order.** A size is what the step touches; those of 7 to 9 are estimates.

| step | what | size | ends when |
|---|---|---|---|
| 2 | read the router's five debts, against upstream's router (section 6, decision 5) | two tables | `engine_swap_perf_gate.py --check` names no open debt |
| 3 | for each cell lost, a T8 design of its cause; none is known | per cell | the cell is won in a reading |
| 4 | the six liveliness tests and the one regions test on the cooperative engine: a client behind a peer hears no token beyond it, and in scenario 7, two routers over each region of three peers, a peer hears one sample twice (`docs/z8-expected.tsv`) | two defects at least | Z8 reads liveliness 46 of 46 and regions 126 of 126 |
| 6 | done: three of the Rust API's four cells are won and the delivered fraction ties, since its load under `block` drops nothing on either engine; a tie holds no moved build (section 6, decision 5) | the table | `engine_swap_perf_gate.py --check` |
| 7 | done: T7 took `zenoh`'s tokio arm and its forwards out with the move of its default | 100 files | Z8 and E18 hold their tables; the ratchet reads 0 for `zenoh` |
| 8 | done: the capability model is `deploy/wz-config.toml` alone, and the Rust API's use of `wz-capi-coop` is held to it | six files | `wz_config.py --check` |
| 9 | done: `wz-capi-core` deleted (3.12) | 29 source files of 35,264 lines | A1 |
| 10 | read the Windows C ABI job of a Platform run on the tip: no `wz-capi-c` test the last run failed stands as it failed | the run, and a fix for each name it fails | A7 |
| 11 | T9's rows, then `wz-runtime-tokio`, in the order of 3.12 | 3.11, 3.12 | A2 |

Steps 4, 5 and 10 wait on no other step.

## The plan's base

The plan was read on `origin/main` `10b9076680` (2026-12-05). It is the plan the owner's decisions E1, E2 and E5 of
`docs/c-abi-engine-and-memory.md` (lines 54-85) ask for before the tokio engine path is deleted: one
sans-I/O engine, the cooperative one (`wz-capi-coop` over `wz-session-core`, `wz-runtime-coop` and
`wz-session-mcu`), under every preset, and tokio at most a thin driver of it. Section 0 fixes the
acceptance before any code. The note extends phase P5 of that record (lines 277-282), which names
the C libraries only, to the Rust API and the router. It adds what P5 leaves out: the zenoh-c ABI's
own P1 to P4, the Rust API's driver (C) and the router's intermediate form. Every count is read from
the tree at the base (the manifests, `grep`, `wc -l`); every byte figure is a committed reading,
cited where it lies; every figure a step is expected to move is an estimate and is named one.

## 0. Acceptance criteria, fixed before code

The exit is complete when all of these hold. Each is judged by a gate. The gates that do not exist
yet are built by step T0, before any engine code moves.

- **A1. `wz-capi-core` is deleted.** No workspace member depends on it. Judged by T0's exit ratchet,
  `scripts/lib/tokio_exit_ratchet.py` over `deploy/tokio_exit_ratchet.json` (row `dependents` of
  `wz-capi-core` empty).
- **A2. `wz-runtime-tokio` is a dependency of no workspace member.** What survives is the driver
  crate of section 2.5. Its manifest lists two dependencies, `tokio` and the crate that defines the
  engine's drive interface, and the gate holds its dependency list as a table, so no protocol rule
  can be written in it.
- **A3. Every upstream suite is graded on the single engine, at its committed expectation or better,
  before the step that deletes the tokio arm of that preset** (E5):
  - zenoh-pico's API tests (Layer Z), already on the cooperative engine for the pico default;
  - zenoh-c's own tests, Layer C1cc: `zenoh_c_upstream_api_tests_on_wz`, 24 programs
    (`scripts/run-ci.sh:28392-28401`), and the drop-in legs `zenoh_c_examples_on_wz_capi_c_dropin`
    (`scripts/run-ci.sh:28386`);
  - upstream zenoh's tests and examples over the family, Layer Z8 (`scripts/run-ci.sh:13718-13760`):
    no row of `docs/z8-expected.tsv` or `docs/z8-examples-expected.tsv` falls
    (`z8_expectation_gate.py`);
  - Layer E18 `zenoh_api_session`, 25 tests (`scripts/run-ci.sh:29858-29860`), and the legs beside it
    that put a router in the path;
  - wz's routing layers, carried to the cooperative router: C1w routing-accept
    (`scripts/run-ci.sh:11109`), C1x routing-routes (`:11527`), C1y routing-peer (`:11594`), C1ax
    routing-namespace (`:7911`);
  - the zenoh-c ABI's own contract tests, among them the per-face contract
    (`docs/parallel-faces-design.md` section 6).
- **A4. Size.** The pattern `TOKIO_ENGINE` (`scripts/lib/capability_cost_gate.py:664`) is in the forbid
  list of every case and in the require list of none.
  - A step that moves a case moves that case's budget by the reading, as the gate's notes already do.
  - A step of this note that does not move a preset's engine leaves that preset's cases within the
    gate's tolerance.
- **A5. Performance.** No cell of D10 reads worse. D10 is `deploy/pico_perf_ceiling.json`: 84 rows,
  arm W on the cooperative engine against zenoh-pico.
  - Before the step that swaps a preset's default engine, that preset's cells are read on both
    engines: arm W on the cooperative engine against arm W on the tokio engine.
  - Those cells are the zenoh-c cells of `docs/parallel-faces-design.md` section 5, the router's
    fan-out of `docs/router-fanout-cost.md`, and the fan-in lane of `scripts/host-bench/fanin.py`.
    The fan-in lane is a Rust API program, so its cells are the Rust API's swap's (T7), not the
    router's: its subscriber and publishers are peers, and no router stands between them.
  - They show the cooperative engine better on every cell (owner, 2026-12-06; section 6, decision
    5). A cell is read over alternating boots of the two engines and judged as `kit_compare.py`
    judges a host cell (decision D1 of `docs/upstream-parity.md`): the ratio of the cooperative
    engine's median to the tokio engine's, with its 95% bootstrap interval over the boots. The cell
    is won only when the whole interval is on the cooperative engine's side of 1. A tie, a lead the
    interval does not separate from 1, and a loss are all not won; no tolerance wins a cell.
  - That comparison is a new table, built by T0: `deploy/engine_swap_perf.json`, held by
    `scripts/lib/engine_swap_perf_gate.py`, which fails a build read on the cooperative engine whose
    swap has a cell unmeasured or not won, but for the debts of section 6, decision 5. `perf_matrix.py` already records the engine of arm W
    (`scripts/host-bench/perf_matrix.py:2057-2061`) and builds a tokio shape (`:2214-2217`).
- **A6. The coverage ratchet reads 0.** No feature of `wz-capi-pico`, `wz-capi-c` or `wz-zenoh` reaches
  `wz-capi-core` or `wz-runtime-tokio` (T0's exit ratchet, counted from the manifests, only falls):
  its `activate` lists (a feature that turns the tokio engine on) and its `forward` lists (a feature
  that hands a feature on to it by the weak form) all empty.
- **A7. Windows.** The Windows legs of `wz-capi-c` (`.github/workflows/platform.yml:741`, the
  shared-memory arm at `:792-809`) pass on the cooperative build.
- **A8. No row of another lane is closed by porting a body onto the tokio engine.** A row whose work
  left is the tokio engine's closes by the deletion step section 4 names.

## 1. Inventory, read from the code

### 1.1 Where the tokio engine is

- **`wz-capi-core`** has 45,441 lines under `src` and 147 features (default at
  `crates/wz-capi-core/Cargo.toml:55-177`). It is a session model over the runtime, not an ABI:
  - `drive::open_blocking` (`crates/wz-capi-core/src/drive.rs:5000`);
  - the drive forms `FaceDrive` (`drive.rs:537`): `Serial` for pico, `PerFace` for zenoh-c
    (`drive.rs:3942`);
  - the face registry `SharedSession` (`src/faces.rs:2982`) and its `impl SessionEngine`
    (`src/engine_port.rs:299`), and `impl SessionDrive for SessionState` (`engine_port.rs:57`);
  - the router node `RouterState` (`src/drive/router_node.rs:45`);
  - the engine's half of the open plan: what it carries, `TokioEngine` (`src/open_plan.rs:31`),
    and the plan joined with an ABI's choices, `IntoArguments` (`src/open_plan.rs:57`); the plan
    itself, `OpenPlan`, is `wz-open-plan`'s since T1a (`wz-open-plan/src/open_plan.rs:1030`).

  It re-exports the runtime as `runtime` (`src/lib.rs:108`).
- **`wz-runtime-tokio`** has 258,721 lines under `src` and 166 features. It holds the tokio engine:
  `session/` (45,071 lines), `session_glue.rs`, `face_pump` (`src/lib.rs:169`), `accept_loop.rs`,
  `writer_queue.rs` and the link pipelines. It also holds every plane only that engine runs: the router
  data plane, storage, the admin space, the interceptors, plugins and the REST bridge.
- **Who takes them.**
  - `wz-capi-c` takes both unconditionally: the core at `crates/wz-capi-c/Cargo.toml:451`, the runtime
    at `:502`.
  - `wz-zenoh` takes them through `engine-tokio` (`crates/wz-zenoh/Cargo.toml:59`), which its default
    names (`:58`): `wz-capi-core` at `:162` (`transport-qos`, `routing-namespace`, `router-node`) and the
    runtime at `:172`.
  - `wz-capi-pico` takes the core optionally (`crates/wz-capi-pico/Cargo.toml:1667`), through
    `engine-tokio` (`:179`), which its default no longer names.
  - `wz-runtime-tokio` is also a dependency of `wz` (`crates/wz/Cargo.toml:100`), `wz-rest` (`:51`),
    `wz-mesh-client` (`:29`), `wz-integration-tests`
    (`:327`) and `wz-runtime-tokio-test-support` (`:59`).
    Its test support is a dependency of seven crates, each for the tokio engine's session
    fixtures or its in-memory group; the port pickers and the TLS fixtures, which name no engine,
    are `wz-host-test-support`'s (row test-support-split of 3.11).
- **How much of the ABIs' source reaches it** (`grep -o` over `src`):

  | crate | `wz_runtime_tokio::` | `wz_capi_core::` | `wz_capi_port::` | `wz_capi_coop::` |
  |---|---:|---:|---:|---:|
  | `wz-capi-c` | 281 | 172 | 51 | 0 |
  | `wz-zenoh` | 23 | 67 | 36 | 0 |
- **Size cases on it.** `capic-client` (budget 3,021,848, `capability_cost_gate.py:1663`), `-small`
  (`:1678`), `capic-scout` (`:1728`), `capic-peer` (`:1735`), `capic-router-node` (6,404,412, `:1834`),
  `capic-default` (11,336,200, `:1995`) and `capic-default-lean` (`:2075`). No pico case builds it:
  `pico-default` forbids `TOKIO_ENGINE` (`:1596`). Its budget is still the tokio era's until a reading on
  the cooperative engine moves it (`:1591-1593`).

### 1.2 Capabilities only the tokio engine has (21)

| # | capability | the tokio body | feature | who needs it | on the cooperative engine |
|---|---|---|---|---|---|
| 1 | the router node: forwarding between faces, the router and peer hats, token tables, the interest broker, link-state routes | `RouterForwarder` (`crates/wz-runtime-tokio/src/router_forward.rs:3075`; the file 35,231 lines, `router_forward/` 13,014 more), `RouterState` (`wz-capi-core/src/drive/router_node.rs:45`), modules at `wz-runtime-tokio/src/lib.rs:2578` (`routing_policy`), `:2622`, `:2674` (`linkstate_interest`), `:2699` (`route_cache`), `:2716` (`future_interest`), `:2740` (`interest_broker`) | `router-node` (`wz-capi-core/Cargo.toml:198`) over the runtime's `routing-peer` (`wz-runtime-tokio/Cargo.toml:1190`), `routing-router-hat` (`:1247`), `routing-token-tables` (`:1256`), `routing-interest-pending-gc` (`:1273`), `router-connect-reconcile` (`:1285`), `router-multicast-faces` (`:1307`) | `capic-router-node` and `capic-default` (`wz-capi-c/Cargo.toml:240`, in its default; `ROUTER_NODE`, `capability_cost_gate.py:682`, required by `capic-default` at `:1999`); `wz-zenoh`'s default (`wz-zenoh/Cargo.toml:162`) | none: `wz-capi-coop` has a listening role (`Cargo.toml:328`) and groups (`:587`), no forwarding role |
| 2 | the namespace of a configuration | `wz-runtime-tokio/src/lib.rs:558` | `routing-namespace` (`wz-capi-core/Cargo.toml:616`, `wz-runtime-tokio/Cargo.toml:717`) | `wz-zenoh` (`:162`), Layer C1ax | not wired (`docs/zenoh-api-on-the-engine.md:203`); the decorator is the session core's (`wz-session-core/Cargo.toml:1134`) |
| 3 | gossip | `GossipCore` (`src/gossip_plane.rs:213`), `GossipPlane` (`:462`) | `gossip` (`wz-capi-core/Cargo.toml:701`) over `routing-gossip` (`wz-runtime-tokio/Cargo.toml:1476`) | `capic-default` (`wz-capi-c/Cargo.toml:231`); pico's opt-in (`wz-capi-pico/Cargo.toml:1345`, which selects `engine-tokio`) | none (decision Q7: an opt-in the cooperative engine starts) |
| 4 | the scouting responder (a peer answers a Scout with a Hello) | `ScoutingResponder` (`src/scouting_responder.rs:202`), `wz-capi-core/src/scouting_responder.rs` | `peer` (`wz-capi-core/Cargo.toml:184`) over `scouting-responder` (`wz-runtime-tokio/Cargo.toml:1956`) | `capic-peer`, `capic-default` (`RESPONDER` required, `capability_cost_gate.py:1999`) | no engine of it; the sans-I/O responder is the session core's (`wz-session-core/src/lib.rs:1059`) |
| 5 | an open from a zenoh configuration document | `OpenPlan` (`wz-open-plan/src/open_plan.rs:1030`, 2,339 lines, read for the opening engine's `EngineCarries`; the tokio engine's half in `wz-capi-core/src/open_plan.rs`, 2,140 lines) over the reader (`wz-open-plan/src/zenoh_config.rs`, 16,130 lines, `lib.rs:1340`) | `open-plan` (`wz-capi-core/Cargo.toml:220`) | `wz-capi-c` (`Cargo.toml:451`), `wz-zenoh` (`open_plan`, `session_defaults`) | none: its `open` reads pico's configuration; `wz-zenoh/Cargo.toml:50-53` states the tokio engine is the only one that opens from a document |
| 6 | storage (the manager, backends, replication, alignment) | `StorageService` (`src/storage_service.rs:124`, `lib.rs:2360`), `storage_manager_service` (`:2489`) | `storage-backend` (`wz-runtime-tokio/Cargo.toml:573`), `storage-replication` (`:636`) | `wz-ap-demo` through `wz` (`wz-ap-demo/Cargo.toml:826`) | none; the backend crate `wz-storage` names only `wz-session-core` |
| 7 | interceptors: access control, downsampling, quota, QoS overwrite | `InterceptorChain` (`wz-router-core/src/interceptor/mod.rs:506` since T1 (c); 5,221 lines), `lib.rs:2662` | `interceptors` (`wz-capi-core/Cargo.toml:580`) over `access-acl` (`wz-runtime-tokio/Cargo.toml:1349`), `:1384`, `:1405`, `:1421` | `capic-default` (`wz-capi-c/Cargo.toml:437`), `wz` (`wz/Cargo.toml:198`) | none; `wz-access-control` names only `wz-routing-graph` and `wz-session-core` |
| 8 | shared memory | `ShmRelay` (`src/shm_relay.rs:99`), `lib.rs:2209-2227` | `transport-shm`, `session-extshm` (`wz-capi-core/Cargo.toml:621`, `:625`; `wz-runtime-tokio/Cargo.toml:865`, `:878`) | `wz-capi-c`'s `zenoh-c-shared-memory` (`Cargo.toml:394`; built and tested on Windows, `platform.yml:792-809`), `wz-zenoh`'s `shared-memory` (`Cargo.toml:114-117`) | none; the extension's codec is the session core's (`wz-session-core/Cargo.toml:562`, `:572`) |
| 9 | multilink | `src/multilink.rs` (`lib.rs:1490`) | `transport-multilink` (`wz-capi-core/Cargo.toml:283`, `wz-runtime-tokio/Cargo.toml:1820`) | `capic-default` (`wz-capi-c/Cargo.toml:296`) | none; codec in the session core (`:1085`) |
| 10 | compression | the runtime's `session-extcompression` (`wz-runtime-tokio/Cargo.toml:857`) | `transport_compression` (`wz-capi-core/Cargo.toml:561`) | `capic-default` (`wz-capi-c/Cargo.toml:429`) | none; codec in the session core (`:505`, `:552`) |
| 11 | user-password and public-key authentication | `wz_auth::pubkey` (`wz-auth/src/pubkey/mod.rs`), `extauth_pubkey_identity` (`src/lib.rs:1453`), `extauth_usrpwd_store` (`:1462`) | `auth_usrpwd`, `access-extauth-usrpwd` (`wz-capi-core/Cargo.toml:564`, `:569`), `auth_pubkey`, `access-extauth-pubkey` (`:303`, `:290`) | `capic-default` (`wz-capi-c/Cargo.toml:302`, `:432`) | none; `wz-auth` is runtime-neutral, the handshake's extension the session core's (`session-extauth`, `:1072`) |
| 12 | QUIC, stream and datagram | `QuicLink` (`src/quic_pipeline.rs:287`, `lib.rs:2243`) | `transport-link-quic`, `-quic-datagram` (`wz-runtime-tokio/Cargo.toml:1121`, `:1132`) | `capic-default` (`wz-capi-c/Cargo.toml:287`, `:289`); pico's opt-in (`wz-capi-pico/Cargo.toml:1389`, selects `engine-tokio`) | none (decision Q6) |
| 13 | the Unix-socket stream link | `lib.rs:2154` | `transport-link-unixsock` (`wz-runtime-tokio/Cargo.toml:1071`) | `capic-default` (`wz-capi-c/Cargo.toml:293`) | none |
| 14 | the vsock link | `lib.rs:2177` | `transport-link-vsock` (`:1091`) | `wz-capi-c`'s opt-in (`Cargo.toml:307`) | none |
| 15 | the reliable UDP link | `lib.rs:2273` | `transport-link-udp-reliable` (`:1144`) | `wz` only | none |
| 16 | the low-latency transport | the runtime's `transport-lowlatency` (`:831`) | the same | `wz-capi-c` (`Cargo.toml:502` list), `wz-zenoh` (`:172` list), `wz-ap-demo` | none; codec in the session core (`:494`) |
| 17 | a subscriber's callback run off the receive | the runtime's `DetachedOffload` (named at `wz-capi-core/Cargo.toml:381`) | `rx-callback-offload` (`:384`) | `wz-capi-c`'s opt-in (`Cargo.toml:267`) | none |
| 18 | a tracing span carried onto the drive's threads and tasks | `wz-platform/src/caller_span.rs`, which both engines cross with | `tracing-instrument` (`wz-platform/Cargo.toml`, `wz-runtime-tokio/Cargo.toml:90`) | `wz-zenoh` (`Cargo.toml:137-138`) | carried by the same carrier (section 3.8, row 12) |
| 19 | plugins, the REST bridge, configuration hot reload and mutation at run time | `plugin` (`lib.rs:161`), the bridge's arms (`lib.rs:765-868`) | `plugin-dynamic-loading` (`:109`), `rest-http-bridge` (`:322`), `adminspace-config-hotreload`, `config-mutate-runtime` (`:1439`) | `wz-ap-demo`, `wz-rest`, `wz` | none |
| 20 | the zero-copy receive | `zero_copy` (`lib.rs:277`) | `runtime-zero-copy` (`:799`) | `wz` | none: an I/O strategy of the tokio links, which the cooperative pump replaces. The io_uring reads that stood beside it are gone, and the facade refuses the feature's name (`debt-coop-engine-has-no-io-uring-read`) |
| 21 | the socket keys of an endpoint's `#config` and of a link kind's configuration: `so_sndbuf`, `so_rcvbuf`, `iface`, `bind`, `dscp` and the QUIC family's three, and the document's `transport/link/tcp` and `transport/link/tls` buffers under them | `LinkSocket` and `LinkDefaults` (`wz-runtime-tokio/src/link_socket.rs` @ `pub async fn resolve(`), over the session core's `LinkSocketOptions` | none of its own: every tcp, tls, udp and quic pipeline of the runtime reads them | a session opened with an endpoint that states one (`wz-zenoh/DEFAULT_CONFIG.json5` @ `/// E.g. tcp/192.168.0.1:7447#so_sndbuf=65000;so_rcvbuf=65000`); the demo's `--link-config` | the two buffers of a `tcp/` and a `tls/` link, under `stream-socket-buffers` (section 3.10): an endpoint's own over the document's kind, given by the host's dial (`wz-runtime-posix/src/stream.rs` @ `pub const fn of_layer(`); `iface`, `bind` and `dscp` of a `tcp/`, `tls/`, `udp/` and `quic/` link, under `link-socket-place` (`wz-runtime-coop/src/socket_place.rs` @ `pub struct SocketPlace<'a> {`); the QUIC family's three stay refused, a row of 3.10's table |

### 1.3 Capabilities the cooperative engine has in part (8)

| # | capability | tokio | cooperative | what is missing |
|---|---|---|---|---|
| 1 | the QoS extension | `transport-qos`, `session-extqos` (`wz-runtime-tokio/Cargo.toml:835`, `:841`), named by `wz-capi-c` (`:451`) and `wz-zenoh` (`:162`) | `wz-runtime-coop/Cargo.toml:363` | `wz-capi-coop` names it nowhere; the negotiation and the priorities on a face row |
| 2 | TLS | rustls (`src/lib.rs:2078`, `wz-runtime-tokio/Cargo.toml:1023`) and the certificate door (`tls-identity-make`, `:1030`; `wz-capi-c/Cargo.toml:252`) | Mbed TLS (`wz-capi-coop/Cargo.toml:633`, `wz-capi-pico/Cargo.toml:1414`) | zenoh-c's TLS keys on the cooperative channel, and the certificate door |
| 3 | zenoh-c's per-face drive: callbacks of different faces run at once, and one blocked callback holds its own face only (`docs/parallel-faces-design.md:60-72`) | `FaceDrive::PerFace` (`wz-capi-core/src/drive.rs:3942`) | `concurrent-reads`, Leader/Followers on the reader's seat (`wz-capi-coop/Cargo.toml:201`, `docs/design/receive-one-reader.md:657-696`) | the bounded callback pool of section 6, decision 4 (each thread a partition of faces), and the contract test on that build; `wz-zenoh`'s blocking wait inside a callback is done on it (3.8, after its table) |
| 4 | the multicast group | `multicast_glue.rs` (7,141 lines, `lib.rs:1658`), `multicast-transport` (`wz-capi-core/Cargo.toml:258`) | `group` (`wz-capi-coop/Cargo.toml:587`), `group-host` (`:599`), `multicast-declarations` (`:621`) | U5-4 and U5-6 (`docs/design/advanced-group-kinds.md:467`, `:469`) |
| 5 | the admin space of a router and of the Rust API (`@/<zid>/...`, read and write) | `lib.rs:750`, `adminspace-core` (`wz-runtime-tokio/Cargo.toml:278`), `adminspace-write` (`:559`), named by `wz-zenoh` (`:172` list) and `wz-rest` | pico's admin space (`wz-capi-pico/Cargo.toml:801`) and the MCU's (`wz-session-mcu`'s `adminspace-core`, `adminspace-fixed`), both over the neutral `wz-admin` | the router's rows; the write half is taken (`wz-capi-coop`'s `admin_space::config`, which zenoh-c's cooperative open declares) |
| 6 | the advanced subscriber's Rust door | `src/advanced_subscriber.rs` (5,570 lines, `lib.rs:2428`) | `advanced` (`wz-capi-coop/Cargo.toml:245`), with `wz-ext-pubsub`'s engine host | the host bound to the core, U1 P2 (`docs/design/one-session-core.md:538`) |
| 7 | the WebSocket, serial, unixpipe and raw Ethernet links | the runtime's pipelines | drivers of the cooperative runtime (`wz-runtime-coop/Cargo.toml:271`, `:263`, `:277`, `:285`) that pico already selects (`wz-capi-pico/Cargo.toml:1421`, `:1428`, `:1379`) | `wz-capi-c` forwards `transport_ws`, `transport_serial`, `transport_unixpipe` to the tokio engine only (`Cargo.toml:291`, `:305`, `:306`) |
| 8 | the application link and the switchboard | `transport-link-app` (deleted: the program's transport is the cooperative engine's alone), `switchboard` (`wz-runtime-tokio/Cargo.toml`) | `app-transport` (`wz-capi-coop/Cargo.toml:578`), `switchboard` (`wz-runtime-coop/Cargo.toml:391`) | `wz-ap-demo`'s switchboard runs on the tokio one (`src/runner.rs`); its app machine `wz-ap-demo-app` names the session core alone |

### 1.4 What retires with the engine (8)

- `rx-busy-poll` (`wz-capi-core/Cargo.toml:603`), read from `WZ_CAPI_RX_BUSY_POLL_US` at
  `src/drive.rs:5247`. Named by `wz-capi-c` (`Cargo.toml:451`) and by pico's opt-in
  (`wz-capi-pico/Cargo.toml:1370`). The feature retires; what it does for zenoh-c does not: the
  cooperative pool's owners look for input awake before they sleep (`wz_capi_coop::set_read_spin`),
  for as long as the same variable states.
- `serial-drive-own-thread` (`wz-capi-core/Cargo.toml:593`; pico `:1369`).
- `FaceDrive` as an engine's choice (`src/drive.rs:537`). Its two forms become driver forms: E2's B
  with one reader for pico, and with `concurrent-reads` for zenoh-c.
- The runtime pool (`wz-runtime-tokio/src/lib.rs:1528`) and `WZ_CAPI_WORKER_THREADS`
  (`docs/parallel-faces-design.md:58`).
- `wz-session-core`'s `fixed-by-engine-tokio`, the policies that engine runs one way. It is named by
  pico's `engine-tokio` (`wz-capi-pico/Cargo.toml:179`).
- `wz-session-core`'s `scout_static`, the static-locator synthesis under `scouting-static`, which only
  the tokio engine's static open reads. The cooperative engine walks the open plan's endpoints by
  its dial set (`wz-capi-coop/src/open_plan.rs` @ `fn dial_set(role: WhatAmI) -> DialSet {`), a
  walk upstream gates by no switch, so the atom's evidence moves there and `wz-runtime-coop`'s
  re-export of the module goes with it.
- The host's budget of fragments (`set_fragment_tx_budget` under `tx-fragment-credit`), which only
  the tokio engine's tests set: no open of the cooperative engine states one, and its unicast send
  either waits for room for a whole chain or refuses the chain before its first fragment
  (`wz-capi-coop/src/engine.rs` @ `Some(Ok(Probed::Chain)) => (Err(FanoutError::RetriedChain), None),`).
  The chain-abandon marker the budget drove leaves that engine where a group lane stays full part
  of the way through a chain (`wz-capi-coop/src/tests/group.rs` @ `mod cut {`), so the zenohd leg
  that set the budget (`wz_fragment_tx_zenohd_interop.rs`) retires and the foreign witness of the
  marker moves to a group member of a stock zenohd on that path.
- The `admin-read` key of the tokio hosts' configuration space
  (`wz-runtime-tokio/src/session/admin_space.rs` @
  `AdminConfigWriteOutcome::Apply(AdminConfigWrite::AdminReadPermit(read)) => {`), which sets the
  node's read permission from outside. It is not carried over, on purpose: a client that holds the
  write permission alone would grant itself the read one, which upstream's node refuses with every
  key outside `plugins/` (`zenoh/src/api/config.rs` @
  `fn ensure_config_key_is_dynamically_writable`), and the cooperative engine's node refuses the same
  way. The key, its intent in `wz-admin` and the legs that drive it go with the engine. A need to
  change the read permission of a running node would be a feature of its own, off by default, under a
  permission of its own.

The decision record already retires the first two (`docs/c-abi-engine-and-memory.md:160-162`, and P3
at `:259-274`).

### 1.5 Features that carry only a name

`wz-capi-core` declares 95 features that `wz-capi-coop` does not (names compared at the base). Most of
them have no body in the core: they are `[]` there, and the body is the ABI crate's or a neutral
crate's. Examples are `e2e-sender` (`wz-capi-core/Cargo.toml:308`), `config-verdict` (`:334`),
`lifecycle-doors` (`:341`), `segment-sender` (`:346`), `switch-doors` (`:389`) and the behaviour
carriers at `:428-558`.

They move by pointing the zenoh-c ABI's forward (`wz-capi-c/Cargo.toml:256`, `:262`, `:285`, `:404`,
`:410`) at the cooperative engine's or the pico ABI's feature of the same name; no body moves. The
ratchet counts them (A6); the tables above do not.

### 1.6 Counts

- 21 capabilities with no cooperative form (1.2), 8 with a part of one (1.3), 8 knobs that retire (1.4).
- Features that reach the tokio crates:
  - `wz-capi-pico`: 7 of 122 (`engine-tokio`, `gossip`, `serial-drive-own-thread`, `rx-busy-poll`,
    `transport-link-quic`, `transport-link-tls`, `pinning-lock`), and 111 more that forward to it
    weakly (`wz-capi-core?/<feature>`);
  - `wz-capi-c`: 49 of 50 (all but `zenoh-c-no-unstable-api`), and the crate itself without any
    feature. Read again at `d732dd87fb`: 53 features, `engine-tokio` the one that activates the
    tokio crates, 50 that forward to them weakly; each has a cooperative or an engine-neutral
    body but for three parts (the five extension doors, `switch-doors`' all-or-none form, the tokio arm);
  - `wz-zenoh`: 14 of 17 (8 select `engine-tokio`, 6 forward to it weakly).
- Members with `wz-runtime-tokio` among their dependencies: 10; with `wz-capi-core`: 3.

### 1.7 What the reading changes about the cost

The largest planes only the tokio engine runs are already written as code that is called, not as
tasks. Read by `grep -c` at the base (lines, lines naming `tokio::`, lines with `.await`):

| source | lines | `tokio::` | `.await` |
|---|---:|---:|---:|
| `router_forward.rs` | 35,231 | 3 | 0 |
| `router_forward/` | 13,014 | 24 | 9 |
| `interceptor/` | 5,221 | 0 | 0 |
| `zenoh_config.rs` | 16,130 | 2 | 1 |
| `route_cache.rs`, `future_interest.rs`, `linkstate_interest.rs`, `linkstate_routes.rs`, `interest_broker.rs` | | 0 | 0 |
| `storage_service.rs` | | 1 | 0 |
| `accept_loop.rs` (async glue) | 9,593 | 153 | 178 |
| `multicast_glue.rs` (async glue) | 7,141 | 98 | 102 |
| `session/` (async glue) | 45,071 | 62 | 29 |

What ties the router to tokio is its crate and its seams. `router_forward` names (`grep -o` over both):

- `crate::session_glue` 36 times;
- `crate::shm_relay` 13;
- `crate::accept_loop` 12;
- `crate::multicast_pipeline` 8;
- `crate::writer_queue` 5.

So the exit lifts the called planes out unchanged, behind a face seam (T1). It deletes the async glue
rather than porting it, because the cooperative engine already has its own pump, listening role and
group.

## 2. The target

### 2.1 One engine, three driver forms

Every preset takes the layers of `docs/design/one-session-core.md` 3.1 (lines 52-67):

- L4, the doors: the pico ABI, the zenoh-c ABI and the Rust API;
- L3, the session core;
- L2, the per-face transport value;
- L0, the cooperative pump over a host layer: `wz-runtime-posix` on Linux and Windows, Zephyr, the MCU
  stacks.

The drivers are E2's (`docs/c-abi-engine-and-memory.md:62-68`): (A) caller-driven, (B) a driver thread
or threads over the host's readiness, (C) an async adapter. A driver holds no rule of the protocol. It
calls the engine's read, step and due time and nothing else.

### 2.2 `wz-capi-c`

The zenoh-c ABI runs over `wz-capi-port` and the cooperative engine, as `wz-capi-pico` does: the
`os-host` form (`wz-capi-pico/Cargo.toml:233`) over `wz-runtime-posix`, on Linux and on Windows. Its
doors reach the session through the receiver pico's doors use. That is the port's traits today, and
D3's `SessionApi` once D3-8 lands (`docs/design/one-call-path.md:421`, row G1), so one change moves
both ABIs.

- **Contract differences from pico** are a driver form and the preset's policies, never a second rule.
  zenoh-c's callbacks run on a bounded pool (section 6, decision 4): each thread owns a partition of
  the faces and runs their callbacks, so a face's callbacks stay in order on its one thread. The pool
  is sized from the configuration's runtime thread setting, the core count by default. It is T8's
  thread-per-core shape on the client side.
- **It opens from a zenoh document** through the open plan's factory for the cooperative engine
  (`docs/zenoh-api-on-the-engine.md` 5.2, layer 2: `open(plan)` is an operation of an engine).
- **It takes the zenoh-c ABI's own P1 to P4** (`docs/c-abi-engine-and-memory.md:295-302`): first the
  cooperative engine with `std` and the heap, then its own rows of the no-heap ratchet (E3). This note
  moves the engine; the heap is P2's.

### 2.3 `wz-zenoh`

The Rust API runs over the same session. A driver steps the engine: one driver thread (form B, the
cooperative engine's read task under `threads`, `wz-capi-coop/Cargo.toml:189`), or a task of the
program's own executor (form C).

Every future the API returns completes by a waker that L3 wakes when the row the future waits on
changes: a get's row, a declaration's answer, the dial face's open, a close. The futures therefore
need no executor of wz's: they are executor-agnostic. The driver holds no rule.

D4 of `docs/zenoh-api-on-the-engine.md:111-121` requires that a blocking wait inside a callback does not
deadlock. With the partitioned pool of decision 4 the wait marks its owner blocked, whose other faces
the other owners take, so it is met when the reply arrives on any other link. A get whose reply can
only arrive on the callback's own link ends at its timeout, as upstream's does. A wait that would
leave no owner, or no shared receive buffer, to read with, and every wait in a build with one
reader, is refused with a named error, as D4 already requires.

T7 started on form B: `wz-zenoh`'s `engine-coop` opened a session with the read task and the
keep-alive thread `wz-capi-coop` runs beside it, and the API's futures are completed by callbacks
and channels as they are on the tokio arm. Form C is in on a POSIX host. The engine arms its read for
a driver in the read task's place (`driven-reader`, `crates/wz-capi-coop/src/engine/driven.rs`). A
turn steps the session with no wait and hands out the handles its read would wait on next, with the
bound of that wait (`DrivenSession`, `crates/wz-capi-port/src/drive.rs`). `wz-driver-tokio` waits
on those handles with `AsyncFd` and turns again (`read_turns`, `lease_turns`). `wz-zenoh` runs the
read on the receive runtime and the keep-alives on the transmit runtime, as upstream's receive and
transmit tasks run there (`start_turns` in `crates/wz-zenoh/src/api/session/coop_engine.rs`). A
stop or a close waits for the driver to end the run; one made from a callback of a turn waits for
nothing. Windows keeps form B.

The read team is driven too. `wz-zenoh` arms its read for the library's driver as a team
(`arm_driven_team`): the faces the read establishes go to the process's owners as the read task's
do, so the callbacks of two links run at once. On a POSIX host each owner is a task of the receive
runtime (`drive_read_team`, `owner_turns`), turned on its readiness set's descriptor, and each face
an owner of its own, as each link's receive task is upstream: the callbacks run on the runtime's
workers (2 unless `ZENOH_RUNTIME` names them, whatever the host's CPUs), any two links' at once.
On Windows the owners are the pool's threads, max(CPUs, 2) of them. A read armed for a program's own
driver gives no face to the pool: the program's driver reads the whole session. A session that
holds the program's transport makes no readiness set (`JoinedWaits`), so its faces stay with the
reader's seat as well.

The door for a driver of the program's own (`program-driver`, a wz-only door of `wz-zenoh`, off by
default; it names the cooperative engine, so it turns `engine-coop` on) hands the same run to the
program. `open(config).for_driver()` resolves to the session and its `SessionDriver`, the session
as a `DrivenSession` armed for the program's driver where the open would arm it for its own tasks.
Its contract:

- **One contract for both drivers.** The open makes the session as every open of this crate does,
  and arms the read for the program in place of `start_turns`. The driver makes the turns
  `wz-driver-tokio`'s tasks make: the read's turns, and the keep-alives' turns beside them
  (`lease_turn`), as upstream sends them from each link's transmit task apart from the callbacks.
  `SessionDriver::drive` is both on one future for a tokio runtime of the program's; a program on
  another executor makes the turns itself, on the handles each turn names.
- **A session nobody turns is not served.** From the open's return until the driver's first turn,
  and while the driver's task does not run, nothing is read, no callback is called, no get's
  timeout is judged and no keep-alive leaves; past its lease its peers close it. The program
  starts the driver as it takes the session.
- **A callback runs inside the turn** that read what it is handed, on the thread the driver's task
  is on for that turn, whatever the flavor of the program's runtime. The crate's rule for a
  delivery made from a thread that drives a single-threaded runtime (queue it to the receive
  runtime) is not applied in a turn: it would start the receive runtime's threads for a program
  that asked for none.
- **D4.** A wait that blocks inside a callback (a receive, an iteration over a get's replies) gives
  what has arrived, and with nothing arrived is refused by name: only the turn the callback is
  inside could end the wait.
- **What is not refused.** A wait that blocks outside a callback on the thread the driver's task
  needs (the one thread of a single-threaded runtime): its reply can only come from a turn that
  thread cannot make. No executor can tell a task that blocks; the async forms (`recv_async`,
  `.await`) wait in the executor, and a wait on another thread is served by the driver.
- **Close.** A close waits for the driver to end its run, as it waits for the library's task: the
  handles a turn named stay registered with the driver's reactor until the run ends. A program
  therefore closes the session where the driver's task can still run, or ends the driver first:
  the run ends when the last `SessionDriver` goes, the future of `drive` among them. A close
  made from a callback of a turn waits for nothing.
- **Threads that stay the library's:** the one a peer's scouting finds its nodes on, where the
  document scouts. It reads its own sockets, never the session's faces, and the faces it dials come
  up in the driver's turns.
- **A build that runs the tokio engine** (one that names `engine-tokio` too) refuses the open by
  name: its faces are read by tasks of its own, and it hands out no run.
- **Not in this door:** the door under `wz::ext`; the measured comparison of form C under a
  program's executor with form B (A5).

tokio stays in the graph through the family crates whose upstream surface names tokio: `wz-zenoh-runtime`,
`-task`, `-sync`, `-util`, `-core` and `-shm` each depend on `tokio`. That is the drop-in's API, not an
engine.

### 2.4 The router

- **End state (decision 6):** the router's faces on the process's pool of owners, the shape decision 4
  gives zenoh-c's callbacks: each owner a thread that holds a share of the faces, two of them unless the
  program or `ZENOH_RUNTIME` names a width (`crates/wz-capi-coop/src/engine/owners.rs` @ `pub(crate) fn width(`). A router face is read on its owner
  with nothing of the session held: the read hands each unit to the router's inbound seam
  (`crates/wz-capi-coop/src/engine/direct.rs` @ `RouterInbound::read_unit(`), and a face the router
  reads goes to an owner like any other (`crates/wz-capi-coop/src/engine/direct.rs` @ `fn ownable(`,
  which keeps back only one the
  router gates). The tables are the router's own, shared among the owners by the
  `routing-table-sharing` policy (`docs/router-table-snapshots.md`). P7's one engine per core with
  rings between cores (`docs/c-abi-engine-and-memory.md:67-68`) is not built: it would copy the
  tables to every core and broadcast every declaration to them, and no measured cell asks for it yet.
- **Intermediate, stated:** one cooperative engine holding the router role over every face.
  - Its tables are the router tables T1 lifts out of `wz-runtime-tokio`, unchanged, behind the face
    seam. There is no second router.
  - Receive runs in parallel across faces by `concurrent-reads`.
  - A table write is made under the session's lock.
  - A face's frames are written under that face's own send lock, from a plan made under the session's
    lock, with no writer task. This is the lock order of `docs/design/one-session-core.md:189-198`.
- **Its default:** the intermediate becomes the router preset's default only if it wins every
  measured cell from the tokio router (A5, decision 5); otherwise the default waits for T8.

### 2.5 What survives of `wz-runtime-tokio`

At most one small crate survives: the driver form C over tokio, for a program that runs tokio and
wants no driver thread. On Unix it registers the engine's wait handles with tokio's reactor
(`AsyncFd`), calls the engine's step on readiness and at the engine's due time, and wakes nothing
itself: the wakers are L3's. `AsyncFd` is Unix-only, so on Windows the driver is form B. Its proposed
name is `wz-driver-tokio`, and the crate is in (`crates/wz-driver-tokio`, 2.3).

Everything else goes:

- **Deleted:** the engine (`session/`, `session_glue.rs`, `face_pump`, `accept_loop.rs`, `writer_queue.rs`,
  the link pipelines, `reconnect.rs`), the multicast glue, the runtime pool and `zero_copy`.
- **Moved first and kept (T1):** the router tables, the interceptors, the zenoh configuration reader,
  the gossip core and the storage service. They are called code, so they survive in the crates they
  move to.

## 3. Steps

Each step lands alone, keeps every lane green, and deletes what it replaces in the same commit series.
The size columns are estimates unless a cell is 0 by construction; section 3.1 gives their basis.

| step | moves | deletes | graded by | waits on | capic-default | capic-router-node | pico-default |
|---|---|---|---|---|---:|---:|---:|
| **T0** | the gates of section 0: the exit ratchet (A1, A2, A6) as a `scripts/lib` module with `--selftest` and `--check` and a committed table counted from the manifests; the engine-against-engine performance table (A5); the reading of the tokio share of the capic cases (3.1) | nothing | its own selftest | nothing | 0 | 0 | 0 |
| **T1** | four lifts, each its own commit, out of `wz-runtime-tokio` and `wz-capi-core`, unchanged, behind seams, into the crates of decision 2: (a) the zenoh configuration reader with the open plan and `session_defaults.rs` into `wz-open-plan` (the plan moved with its reading and its refusals, read for what each engine states it carries, a constant of its build (`EngineBuild::CARRIES`), so two engines built together keep their own refusals; `into_arguments`, `AbiChoices` and `OpenArguments` stay with the engine); (b) the router tables (`router_forward` and its routing modules) into `wz-router-core`, behind a face I/O seam that replaces the 36 uses of `session_glue`; (c) the interceptors into `wz-router-core` (the compile of the document's policy keys moved ahead into `wz-open-plan` in T1a, as the open plan's `PolicyStatement`, so (c) moves the runtime interceptors: the chain, its contexts and the enforcers, each context answering the time from its engine's clock (`InterceptorContext::now`), and the rule types beneath them (`interceptor_rules`), which the reader re-exports and compiles into the core's configuration (`PolicyStatement::interceptor_config`), so the reader depends on the core as it does for gossip and never the reverse; the runtime keeps its old path to them and the document's compile in `interceptor/document.rs`; the `interceptors` feature still pulls the `std` crates `wz-routing-graph` and `wz-access-control` into the router core's graph, a residue paid at T4, when an MCU image carries the interceptors); (d) `GossipCore` into `wz-router-core` (done with T2's gossip, `wz-router-core/src/gossip.rs`); the router's admin rows (`admin_sessions`, `admin_subscribers`, `admin_queryables`, methods of `RouterForwarder` reading its tables) move with (b), and the face's row is already the router core's (`face_io`); `StorageService` stays with the tokio engine until T4, when the cooperative engine hosts a storage and that second real use fixes the seam (a host that declares the capture and the answer, a handle, the transport-unavailable reading and the fallback stamp): today everything around it that names no engine is already `wz-storage`'s (`StorageState`, the backends, the digest), and what is left is the binding to the tokio `Session`, with one implementation. Open for T4: whether that binding's home is `wz-router-core` or `wz-storage`, since a storage is hosted on client and peer sessions too, not only by a router | the old modules (a move) | the moved unit tests; C1cc, E18, Z8 and the routing layers, all still on the tokio engine and unchanged; `wz-capi-c/tests/open_refusals.rs` for (a) | none of U1, D3 or U5; (b) is not integrated beside U1 S1h, which edits `session_glue` (section 4) | 0 to +0.5% | 0 to +0.5% | 0 |
| **T2** | pico's tokio path out, in this order: T2a, the tokio drive's two switches (`serial-drive-own-thread`, `rx-busy-poll`) retire; T2d, `transport-link-tls` answered on host targets by rustls's sans-I/O connection driven by the cooperative link layer, the seam `tls-mbedtls` uses, with the crypto provider upstream zenoh uses at the pinned version, and on MCU images by Mbed TLS (decision 3); T2b, gossip (Q7) as a plane of the cooperative engine; T2c, QUIC (Q6) by quinn-proto's sans-I/O connection on the same link seam; T2e, `engine-tokio` out. No capability leaves the pico library on the way: each of T2b to T2d runs its drop-in legs on the cooperative build before T2e deletes the tokio arm | in `wz-capi-pico`: `engine-tokio`, `serial-drive-own-thread`, `rx-busy-poll`, the optional `wz-capi-core` dependency, pico's arm of the doors' engine type; `fixed-by-engine-tokio` in `wz-session-core` | Layer Z (`pico_c_examples_on_wz_capi_dropin` and the other pico legs); pico's TLS and QUIC legs on the cooperative build; new size cases for the two opt-ins | Q6, Q7; pico's own suites on the cooperative engine (decision 1) | 0 | 0 | 0 |
| **T3** | the zenoh-c ABI on the cooperative engine beside the tokio one, as D4 of `docs/capi-pico-on-coop-engine.md` grew pico's: features `os-host` and `engine-tokio` in `wz-capi-c`, tokio the default; door families (open, put and subscribe, get and query, liveliness, matching, advanced, scouting, configuration doors) moved from direct runtime calls onto the port, one family a commit; the open plan's cooperative factory | each family's direct `wz_runtime_tokio::` and `wz_capi_core::` uses (281 and 172 at the base) | C1cc on the tokio default, unchanged; the client legs of C1cc on the cooperative build as each family arrives; new `capic-client-coop` and `capic-peer-coop` cases | D3's receiver (D3-8, or the port's traits as pico's doors use them until then); U1 P2 for advanced | -1% to +1% | -1% to +1% | 0 to +0.3% |
| **T4** | the cooperative engine gains what 1.2 and 1.3 list for zenoh-c's default, one capability a commit (T4a to T4p): the namespace; the QoS extension and the low-latency transport; compression; authentication; multilink; shared memory; interceptors; the scouting responder; QUIC from T2, the Unix-socket and vsock links, and zenoh-c's forwards to the existing WebSocket, serial and unixpipe drivers; zenoh-c's TLS keys and the certificate door on T2's rustls provider; the callback offload as a driver form; the span carried by the driver; the admin space's write half; zenoh-c's callbacks on the bounded, partitioned pool of decision 4 | each capability's tokio-only row in the ratchet | for each: its zenoh-c test on the cooperative build (C1cc legs, the matching `wz-capi-c` test, `docs/parallel-faces-design.md` section 6 for the drive); Layer C1ax for the namespace | U1 S1 (multilink and the per-face drive are built on face rows); U5-4, U5-6 for the group; D1's `concurrent-reads` (`receive-one-reader.md` 8.4) | 0 | 0 | 0 |
| **T5** | the router role on the cooperative engine, the intermediate of 2.4, over T1's router tables; a `capic-router-node-coop` case first, the swap of `capic-router-node` only when A5's router cells are all won (else at T8) | the tokio router node (`wz-capi-core/src/drive/router_node.rs` and `router_node/`) at the swap | C1w, C1x, C1y, C1ax on the cooperative router; Z8's router-mode rows; the cells of `docs/router-fanout-cost.md`; `router_node/engine/port_tests.rs` carried to the new engine | T1b; U1 S1 and S2; U5-6 | 0 | 0 at landing; at the swap -25% to -50% | 0 |
| **T6** | `wz-capi-c`'s client and peer builds onto the cooperative engine: every capic case without `router-node` built there, C1cc graded there (A3); its default follows with the router's swap (T5, or T8 if a router cell is not won), and C1cc's router legs with it | at T6, `wz-capi-c`'s tokio arm for every build without `router-node`, the tokio multicast form's remaining rows (section 4) and `rx-callback-offload`'s tokio body; at the router's swap, the rest of the arm and its dependencies at `Cargo.toml:451` and `:502`, and `TOKIO_ENGINE` leaves `capic-client`'s require list (`capability_cost_gate.py:1671`) for every capic case's forbid list | C1cc whole (24 programs and the drop-in legs); every `wz-capi-c` test; the Windows legs (A7); the zenoh-c performance cells (A5) | T3, T4; not the router (decision 5) | 0 at T6 (it holds `router-node`); -10% to -30% at the router's swap | 0 at T6; at its swap | 0 |
| **T7** | `wz-zenoh` onto the cooperative engine with driver C (2.3); its `engine-tokio` feature and the 13 others that reach the tokio crates move to the cooperative engine | `wz-zenoh`'s tokio arm; **`wz-capi-core`, whole**, since this was its last consumer (pico left at T2, zenoh-c with the router's swap) | E18 `zenoh_api_session` (25) and the router-ordering legs; Z8 tests and examples (A3); the D4 rule's test (a blocking get inside a callback); the fan-in lane (A5) | T4 (namespace, shared memory, QoS); the router's swap (T5, or T8), since `wz-zenoh`'s default holds `router-node`; D3-8 helps but does not block | 0 | 0 | 0 |
| **T8** | the router on the pool of owners (decision 6): the routed differential with a wz router (3.9, row 1), the A5 reading of the router cells on both engines (`bx --checks router-engines`, section 3.9 row 2), and, for each cell that reading loses, a design of its cause | the intermediate's single engine as the router default | the router's performance cells; the routing layers again | T5; U1 S1 to S3 | 0 to +2% | +1% to +5% | 0 |
| **T9** | the rest of `wz-runtime-tokio`'s consumers onto the cooperative engine: storage, plugins, the REST bridge and configuration hot reload over the router preset (`wz-ap-demo`, `wz-rest`, `wz`), the switchboard (`wz-ap-demo-app`), `wz-mesh-client`; then the crate itself. | **`wz-runtime-tokio`**, all but the driver of 2.5; the test support's tokio harness | `wz-integration-tests`' storage and REST targets; the demo's E-layer legs | T5, T1d | 0 | 0 | 0 |

T2e is in: `wz-capi-pico` names no `engine-tokio` and has no `wz-capi-core` dependency, `fixed-by-engine-tokio` is gone from `wz-session-core`, `wz_config.py` states the cooperative engine for every pico build, and the pico lanes of `scripts/run-ci.sh` build the cooperative library without `std` alone.

T3 is in: every door family of `wz-capi-c` (open, put and subscribe, get and query, liveliness, matching, advanced, scouting, the configuration doors, and the group) reaches its session through the port on `os-host`, and each `wz_runtime_tokio` or `wz_capi_core` name left in `crates/wz-capi-c/src` (53 at `e306507458`, from 281 and 172 at the base) is a comment, a test, or sits behind `engine-tokio`, which T6 deletes, or behind `wz_tokio_node`, the tokio router node, which the router's swap deletes. The families moved in `18fd28852e` (open), `681ebb2f01` (put and subscribe), `fcefdfc485` and `9343c0013b` (get, querier and queryable), `06a6cbd08e` and `749e928a1f` (liveliness), `6df59f7cd1` (matching), `d4e2af2d23` (advanced), `5295aa7a86` (scouting) and `4133ec5ca1` (configuration). The open plan's cooperative factory is `CoopBuild` (`wz-capi-coop/src/open_plan.rs`), and each tokio size case of the zenoh-c ABI has its cooperative twin beside it (`capic-client-coop`, `capic-client-small-coop`, `capic-scout-coop`, `capic-peer-coop`, `capic-default-lean-coop`, `capic-router-node-coop`). The 43 features of `wz-capi-c` on the exit ratchet's `forward` list reach the tokio engine by the weak form alone and go with its dependency at T6; its `activate` list holds `default` and `engine-tokio`, no capability.

T6 is in for the client and peer builds: a zenoh-c build without `router-node` runs on `os-host`, and `wz-capi-c` refuses `engine-tokio` without `router-node` by name (`src/lib.rs`). `wz_config.py` chooses a zenoh-c build's engine by its router node (`[engine]` in `deploy/wz-config.toml`); the size cases `capic-client`, `capic-client-small`, `capic-scout`, `capic-peer` and `capic-default-lean` are the cooperative builds under their old names, and `capic-router-node` is the one tokio case of the zenoh-c ABI left, with `capic-router-node-coop` beside it until the router's swap. The swap's cells were all won on the measuring host before the move, and the engine pair (`parity c-engines`) and its board went with the tokio client build. A library without `router-node` refuses `mode: "router"` (`Z_EINVAL`) by the open plan's `refuse_unrouted_router`, the rule `wz-zenoh` applies on both engines. What T6 leaves is the router's (`docs/design/router-on-coop-engine.md`, "What the router's swap still owes"). Two behaviours follow the engine: the switch doors' statements (`src/switch_doors.rs`) are carried on a session opened as a router, since the session itself routes between its faces, where the tokio node refused them (`Z_EUNAVAILABLE`); and `wz_capi_c_config_get_disposition` and `wz_capi_c_config_honoured` answer the keys `CoopBuild::CARRIES` honours. Callbacks run on the read team's two threads, as zenoh-c's on its two receive tasks, and `zc_stop_z_runtime` stops nothing, since a session's read task ends with its close.

The router's swap is in: `wz-capi-c` has one engine, `os-host`, its default names it, and a build without it is refused by name (`src/lib.rs`). `engine-tokio`, `session/tokio_engine.rs` and the `wz_tokio_node` items are gone with the crate's `wz-capi-core` and `wz-runtime-tokio` dependencies, `deploy/wz-config.toml` has no `[engine]` rule and no `coop_only_abis`, and `wz_config.py` states the cooperative engine for every zenoh-c build. `capic-router-node`, `capic-default` and `capic-default-ext` are graded on `os-host` and `capic-router-node-coop` is gone; the patterns only the tokio engine's image linked stay forbidden with no case to control them (`CONTROL_LEFT`, `scripts/lib/capability_cost_gate.py`). Five of the router's cells are not read (`deploy/engine_swap_perf.json`), and `engine_swap_perf_gate.py` fails the three cases until they are read and won.

**The zenoh shard went at T7.** While `zenoh` had two engines that exclude each other in one selection of the workspace, Layers C1, C1cap and C2 left `zenoh` and `zenoh-ext` out, and Layer C1zen and two legs of C2 built them alone. They are in the three layers again, and the gate's rule of one engine to a selection is gone with its subject. The row `c1-kept` of `lane_forms.toml` stays: it is what the tokio engine's crate and the session core beside it are tested with, which no other member turns on, and the crate takes its names with it (3.12).

**`wz-capi-core` is deleted**, after the router's swap and T7. `wz-runtime-tokio` is deleted by T9, down to the driver crate.

**A group's second numbering at T7.** The tokio engine alone reads the slot a group join carries; the cooperative engine numbers a group's face by its row (`link_sets::group`). What goes with the engine:

- `wz_capi_port::group::GroupJoin::slot` and the slot pico writes into each join (`session_groups::slot_of`, `wz-capi-pico/src/session.rs`): deleted with the engine. Until then the two numberings agree by row, held by `the_groups_are_numbered_by_their_row` (`wz-capi-coop`) and `the_open_joins_the_rows_after_the_keys_group` (`wz-capi-pico`); `slot_of_id` stays, the slot of a group a named set names.

**The link driver's slot seam at T9.** The cooperative drivers lend through `BoxedLinkDriver::tx_lend` alone (D4a-3d, `docs/design/one-send-place.md`); what the trait keeps of the older slot seam is for the tokio engine's drivers, and T9 removes or renames it with them, one line each:

- `BoxedLinkDriver::tx_slot_acquire`: deleted.
- `BoxedLinkDriver::tx_slot_storage`: deleted.
- the default `BoxedLinkDriver::tx_lend`, made of those two (`TxLent::of`): deleted; every lending driver implements `tx_lend`.
- `BoxedLinkDriver::tx_slot_send`: renamed into the send place's words, beside `tx_offer`.
- `BoxedLinkDriver::tx_slot_abort`: renamed, as a lent slot given back unsent.
- `BoxedLinkDriver::tx_slot_spare` and `tx_slot_claimable`: renamed, as answers of the link's slots.
- `BoxedLinkDriver::tx_staged` and `set_idle_flush`, with `IdleFlush`: deleted with the engine's crate; the tokio links alone implement them. `tx_fence` stays, for the lanes of `link-pipeline`.

No gate counts these: `tokio_exit_ratchet.py` reads the manifests, not the trait. A cooperative driver or test that asks `tx_slot_acquire` or `tx_slot_storage` again is a review finding against this list.

**The switchboard at T9** takes no hook in the engine: a subscriber's callback hands each sample to the switchboard (`SwitchboardRegistry::dispatch_pattern`, `wz-session-core/src/switchboard.rs`), over T7's Session, with the key the subscriber resolved, so the peer's alias table is not read. `wz-ap-demo-app`'s `session::attach` declares one subscriber for each pattern of the sidecar's rows, so a row fires once for a sample two patterns meet; the demo calls it once it opens its session on the cooperative engine.

**The demo's single-session run at T9** stands twice for a bounded time. In a build with `engine-coop`, `--coop-engine` runs the `--listen` / `--connect` session on the zenoh API over the cooperative engine (`wz-ap-demo/src/coop_demo.rs`, through the facade's `zenoh-engine-coop`), beside the tokio run (`runner::run_demo`). The run reads `zenoh::FEATURES` before it opens and refuses a build whose zenoh crate turns the tokio engine on, so it cannot run on the tokio engine while it says it runs here; it refuses the flag beside a router run-mode (`--router`, `--router-hat`), which runs on the tokio engine; the mesh (`--peer`, `--client-node`) and the storage host (`--storage-host`) take it. `--reconnect` keeps the session open across the loss of its node, and the engine dials its endpoints again, as upstream's client does when its session closes (`zenoh/src/net/runtime/orchestrator.rs` @ `fn closed_session`).

The tokio run, and what only it reads in `runner.rs`, `tasks.rs` and `teardown.rs`, is deleted when both hold: the demo's E-layer legs that run the single-session run against zenoh-pico and zenohd give the same verdict with `--coop-engine` on an `engine-coop` build as without it, and the list below is empty. A leg's cooperative form carries the `coop_engine` token in its fn name and finds its demo through `wz_ap_demo_coop_engine_binary` (`wz-integration-tests`), which refuses a build without `engine-coop` by the demo's own banner. A leg runs both forms in the lane that runs it, the demo it builds carrying `engine-coop` beside the features the leg reads, so the two forms stand on one binary and one set of peers; Layer E's sweep runs both forms of each of its legs. A leg whose flags the cooperative run refuses has no cooperative form until the row of the list below that names the flag is done, and says so beside it. The first is the liveliness subscriber's round trip (`wz_liveliness_subscriber_round_trip.rs`), whose cooperative lines state the token by its key where the tokio run's state its id.

What the cooperative run refuses by its flag, each a debt of T9 until the run carries it:

| Refused | Why |
|---|---|
| `--declare-id`, `--batch` | the id of a declaration and a batch of puts, doors of the tokio session that the zenoh API has no counterpart of |
| `--link-config`, `--stats-filters`, and wz's policies and runtime limits (a `zext` member) | tuning the configuration the run writes has no key for yet |

The token, the liveliness subscribers and get, the matching the publisher and the queriers watch, and the query's attachment are declared on the zenoh API. Their lines are the tokio run's but for the ids the tokio session hands out (`token_id=`, `interest_id=`, `rid=`), which the zenoh API gives none of. The observers of a remote declaration are watches of wz's declaration watch (`wz::ext::declaration_watch`), whose lines carry the id the peer declared under, as the tokio run's do; the late liveliness subscriber is declared from a task the first Put wakes, not from the callback that saw it.

**The demo's mesh at T9** stands twice the same way. `--coop-engine` beside `--peer` or `--client-node` opens the node on the zenoh API over the cooperative engine (`wz-ap-demo/src/coop_mesh.rs`): a peer, or a client that binds its listen endpoints before it dials its router, as upstream's `start_client` does. Its application is the tokio mesh's: `--publish` puts the marker each tick, `--subscribe` counts what its subscriber is handed, `--unsubscribe-after-data` retracts it once a sample came. Its lines are the tokio mesh's where the zenoh API answers the same question (`listening on`, `declared subscriber`, `received mesh data`, the publisher's learned and withdrawn interest, read off its matching status); what only the tokio forwarder counts (link-states, graph edges, the peers a publisher learned) has no line. A leg whose flags it refuses has no cooperative form until the flag is carried; the legs of wz's link-state extension (`--peer-mode linkstate`) have none, since only the tokio forwarder runs it.

**The demo's sessions mode at T9** stands twice the same way. `--coop-engine` beside `--sessions`, `--check-sessions` or `--device-requires` runs or judges the document's sessions on the zenoh API over the cooperative engine (`wz-ap-demo/src/sessions_coop.rs`): one zenoh session per entry, the same lines as the tokio run (`sessions_run.rs`), and the document keys unchanged, so the rules keep their parity with `deploy_sessions.py`. The engine word is the one argument a document flag takes beside its file, the engine being the whole process's as the document is; a build without `engine-coop`, or whose zenoh crate runs the tokio engine, refuses it. A driver role is written once over the session port (`sessions_driver/port.rs`, `DriverSession`) and played by both engines: `publish`, `put`, `delete`, `subscribe`, `get`, `answer`, `query`, `scout` (with `scouting-active`), `liveliness_token`, `liveliness_subscribe`, `liveliness_get`, `pull`, `forward`, `replay`, `group_member` and `group_view`. A group entry is a zenoh session that listens on the group alone, held to its `access` by the document's `access_control` and, where it governs the group, by the policy `govern-multicast`; the engine joins a lost group again by itself, so the tokio run's lines of the loss and of each join again have no line there but its members leaving and arriving. A listening session is one zenoh session with a face per node that dialled it and plays its driver once, as upstream's does; the tokio run plays it once per accepted link.

The tokio sessions run (`sessions_run.rs` but the loop the two share, `sessions_scouting.rs`, `sessions_access.rs`) and the tokio play of each role are deleted when both hold: the demo's E-layer legs that run `--sessions` give the same verdict with `--coop-engine` on an `engine-coop` build as without it, and the list below is empty.

What the cooperative sessions run refuses, by key path before anything opens (`BuildCapabilities` in `sessions.rs`), each a debt of T9 until the run carries it:

| Refused at | Why | The row goes when |
|---|---|---|
| a scheme other than `tcp` whose link the zenoh crate does not carry (`transport_udp`, `transport_tls`, `transport_quic`, `transport_ws`, `transport_serial`, `transport_unixpipe`, `transport_unixsock-stream`, `transport_vsock`), or whose sockets the host lacks (`sessions.rs`, `coop_schemes`) | the cooperative engine's links (`wz-zenoh`, `api::session::coop_engine::links`) | never while the crate lacks the link: a build without it has no way to open it |

### 3.1 The basis of the size ranges

- **The measured pair.** One engine-against-engine reading exists on one feature set: the client's.
  `pico-client-udp` on the tokio engine read 2,057,617 bytes of text against 1,030,646 for
  `pico-client-coop`, in one run on one host (`docs/c-abi-engine-and-memory.md:16-22`). The tokio
  engine and its runtime were 49.9% of that build.
- **What does not leave with the engine.**
  - The link libraries of zenoh-c's default (rustls on ring, quinn, tungstenite, rsa). They took
    `capic-default` from about 5.1 MB to 8,866,359 when that reading was taken
    (`scripts/lib/capability_cost_gate.py:2007-2008`), and they stay as long as T4 keeps them over the
    cooperative engine.
  - The router tables of T1b, about 48,000 lines that move unchanged.
  - What T4's ports add back.
- **Hence:** `capic-default` falls 10% to 30% when its default moves, with the router's swap (about
  1.1 to 3.4 MB of the 11,336,200 budget), and `capic-router-node` falls 25% to 50% at its swap.
- **A move (T1) is 0 under fat LTO** (`crates/Cargo.toml:450-453`), except where a seam becomes a call
  the compiler does not inline. The +0.5% bounds that, and is read at the step.
- **`pico-default` is 0 at every step.** It links no tokio code: the gate forbids it (`:1596`). Every
  capability T4 adds is behind a feature the pico preset leaves off. The +0.3% of T3 bounds a port
  operation added to a body both ABIs share.
- **T0 turns the estimates into a reading.** `scripts/lib/tokio_share_gate.py` reads, for every
  `capic-*` size case the size lane built, the code bytes of `nm -S -C` whose names name
  `wz_capi_core`, `wz_runtime_tokio`, `tokio` or a `tokio_*` crate, generic arguments included, and
  holds them in `deploy/tokio_share.json`, only falling. Its first rows replace the upper end of each
  range.

### 3.2 The first step to start now

T0 came first: it changed no engine code and is the precondition of "fix the acceptance before any
code". T1a (the configuration reader and the open plan) ran beside it, since T3, T4 and T7 all need
the plan's cooperative factory.

### 3.3 T4e, multilink on the cooperative engine

Upstream's multilink is two things. The first is an extension of each link's handshake (`0x4`).
The second is the transport that holds several links to one peer. Both are on the cooperative
engine: e1 the extension, e2 the transport.

**What upstream does (1.10.2).**

- The extension runs only when `transport/unicast/max_links` is above one. The manager makes its
  key then (`io/zenoh-transport/src/unicast/manager.rs` @
  `multilink: Arc::new(MultiLink::make(prng, config.max_links > 1)?),`), and the open and the
  accept ask for it then (`io/zenoh-transport/src/unicast/establishment/open.rs` @
  `.open(manager.config.unicast.max_links > 1),`;
  `io/zenoh-transport/src/unicast/establishment/accept.rs` @
  `.accept(manager.config.unicast.max_links > 1),`). The key is one ephemeral RSA key of 512 bits
  for the manager, and the peer's key is admitted whatever it is
  (`io/zenoh-transport/src/unicast/establishment/ext/multilink.rs` @
  `auth.disable_lookup();`): it names a peer's transport and authorises nothing.
- A link whose peer already has a transport joins it. Its configuration is compared whole first,
  the multilink key included, and one that differs is closed with `INVALID`
  (`io/zenoh-transport/src/unicast/manager.rs` @ `async fn init_existing_transport_unicast(`, the
  `*existing_config != config` arm; the configuration is `io/zenoh-transport/src/unicast/mod.rs` @
  `pub(crate) struct TransportConfigUnicast {`, its equality derived).
- Only links taken from a port are counted: one past `max_links`, or past one for a transport
  that did not negotiate the extension, is closed with `MAX_LINKS`
  (`io/zenoh-transport/src/unicast/universal/transport.rs` @
  `if let TransportLinkUnicastDirection::Inbound = link.inner_config().direction {`). Links the
  node dials are not limited.
- The transport lives while it holds a link: losing one link deletes the transport only when it
  was the last (`io/zenoh-transport/src/unicast/universal/transport.rs` @
  `pub(crate) async fn del_link(`, then `if is_last {`).

**e1, the extension.** A session whose
`OpenAsks::max_links` is above one makes its key at the open (`wz_runtime_coop::peer_links`), and
each link it dials or takes runs the session core's `MultiLinkDispatch` over `wz-auth`'s method,
so the peer's key is learned and latched (`SessionLinkActions::multilink_pubkey`). A link whose peer
offers none runs without it. The open plan carries the document's count (`OpenPlan::max_links`), and
a build without `transport-multilink` refuses a count above one by name.

**The ultimate form: the face row owns the session core, a link's cell holds its actions and its
`LinkState` alone.** Today each link's cell holds three things: its actions, its `LinkState` and
the `SessionCore` (`wz-runtime-coop/src/transport/state.rs` @ `pub struct ActionsCell<`). The
actions reach the other two by references that count nothing (`link_cells.rs` @
`pub enum PlacedHalves {}`). That is sound for one link, whose cell outlives every use of its core.
It cannot hold two: the session core's join binds a second link to the first link's core
(`wz-session-core/src/session_actions.rs` @ `pub fn joined(`), and a core in the first link's
cell goes with that link, where upstream's transport outlives it. So the core moves to the face's
row, which outlives each of its links. A link's cell keeps its actions and its `LinkState`, and its
actions reach the row's core. With one link per face this changes no behaviour: the row is written
where the cell was, and dropped where the face goes.

**e2a, the kernel in the face's row.** The core that moves is the session core's link kernel
(`wz_session_core::session_actions::SessionCore`), not `wz-capi-coop`'s engine `Core`.

- `wz-runtime-coop`: `ActionsCell` holds the actions and the `LinkState`; `RowSession` holds
  the cell and, beside it, the kernel, and `PumpPlace::session` is the one place in the owner's row
  both are written in. A making refused after the write drops the session whole, the cell first
  (`RowWritten`).
- `wz-capi-coop`: the face's row (`DirectFace`) holds one room for the session (`RowRoom`); the
  parts of the link drop it whole (`PlacedActions`). A build whose faces join drops the two halves
  apart (`RowSession::drop_cell`, `RowSession::drop_kernel`). One place, not two pointers: a build
  without joins carries one pointer and one drop.
- Two halves, not one value: a join drops the kernel a joining link's handshake ran on while the
  link's cell lives, its actions bound to the face's kernel (`SessionLinkActions::joined`), and
  the face's kernel outlives the link the face came up on.

**e2b and e2c, the join and the carriage.** A face's row is a link place already: each
row holds one link's cell, pump, send place (`DirectFace::site`) and gate, and a link taken off a
port is placed in a free row before its peer is known. So the face's set of links is a set of rows:
the face's own row, which holds its place in the face table, its tables and the kernel, and the rows
of the links that joined it. No link moves between rows, which its pinned cell and pump forbid.

- **The decision** is made where the handshake of a row's link has completed at this end
  (`RowLife::bring_up`, with the row's read slot and the session's lock held), as the tokio engine
  makes it at its `Opened` step (`wz-runtime-tokio/src/accept_loop.rs` @
  `fn join_held_session(`), not inside the handshake as upstream's acceptor does before its
  OpenAck: a link refused there has carried nothing, since a link is replayed to only once it is
  brought up. A session without `peer_links` brings the link up as today. With them, and another
  face up to the link's peer, the link is judged (`DirectIo::join_held_face`): keys that differ,
  or one link with the extension and the other without, close it with `INVALID`; a taken link
  past `max_links` taken links of the face, or any second link where neither ran the extension,
  closes with `MAX_LINKS`; else it joins. A dialled link is not counted. Either way the row is no
  face of its own. With `link-admission` on, the admission refuses a second link to a held node
  by the zid rule before this decision, unless both links ran the extension: two such links are
  links of one session, which the join takes or closes, both in the admission's book
  (`LinkBook::reserve_joining`) and in the supervisor's judgement of an up link
  (`FaceSession::joins`).
- **A join** binds the row's actions to the face's kernel and drops the row's own kernel
  (`bind_kernel` in `wz-runtime-coop`, under the row's slot and the session's lock, the row not
  yet up so no send holds it); the face's kernel registers its first link and adds the row's
  (`register_first_link`, `add_link` with `authorize_link`'s witness). The row's records are
  dispatched to the face (`LinkRecords`' `HeldFace`), so what the link carries lands in the face's
  tables; the row is not brought up, so it is told to no watcher, replays nothing and is no leg
  of a publish of its own.
- **Sends** of the face go through the face's actions, whose kernel's set picks a link by
  reliability and priority (`TxRoute::select_link`, `conduit_link_on`), so a send made under the
  face's place writes on another row's link. A build whose faces join links (`wz_face_joins`:
  `transport-multilink` with `listen`) keeps the face's locks where its target gives them: a
  joined row's read reaches the kernel's read-slot values only in its handshake, before the join,
  and a joined link is let go of under the place of the face it joined, which the face's sends on
  it hold (`wz_joins_apart`, `docs/design/coop-multilink-face-locks.md`). The set is
  `std::sync::Mutex` (`LinkSet`), under `transport-multilink` alone.
- **A lost link** of a joined row leaves the set (`del_link`) and lets go of its hold of the
  kernel. The kernel is held by every row of the face's set (`kernel_holds` in the face's row)
  and dropped by the last; the face's row takes no new link while it is held. When the face's own
  link ends (not asked to) while joined rows hold its kernel, the face goes on over them
  (`DirectFace::carry_over`): its link leaves the set, its pump goes, its actions stay for its
  sends, and its life reads no end. When the last joined row goes, the face's link is read ended
  and the face departs as any face does. A face whose own link the session asks to end closes the
  joined links with it.
- **A send pinned to a priority** goes on the link whose band holds it where an endpoint states a
  band (`?prio=`): `a_send_at_a_priority_rides_the_link_whose_band_holds_it`
  (`crates/wz-capi-coop/src/tests/multilink_join.rs:336`).
- **With the router role**, as upstream's router holds several links to a peer: a build of
  `wz-capi-coop` with `router` joins links too, and its router reads a joined link as the face's
  it joined (`CoopEngine::hold_joined_in_router`; S4 of
  `docs/design/coop-multilink-face-locks.md`).

**Where it is.** The decision is `DirectIo::join_held_face`
(`crates/wz-capi-coop/src/engine/direct.rs:5046`), the carriage over the joined links
`DirectFace::carry_over` (`:3922`), held by `kernel_holds` (`:3851`); the router build joins as well
(S4 of `docs/design/coop-multilink-face-locks.md`). The
tests of e2b and e2c are `crates/wz-capi-coop/src/tests/multilink_join.rs:91-557`, the band test
of the bullet above among them (`:336`, under `session-extqos`). `transport_multilink` is in the
ratchet's `forward` for `wz-capi-c` (`deploy/tokio_exit_ratchet.json`).

### 3.4 T4g, interceptors on the cooperative engine

**State: g1, g2 and g3 are in.** The cooperative engine carries the traffic policy of a
document (`access_control`, `downsampling`, `low_pass_filter`, `qos/network`):
`CoopBuild::CARRIES.interceptors` is the feature's (`crates/wz-capi-coop/src/open_plan.rs:63`), `DirectSink` judges and admits
(`crates/wz-capi-coop/src/engine/direct.rs:1226`, `:1237`), and the kinds past the ACL are
`access-downsampling`, `access-quota` (the low-pass filter) and `access-qos-overwrite`
(`crates/wz-capi-coop/Cargo.toml:1056`, `:1064`, `:1073`), each refused by `Security` in a build
without it (`crates/wz-open-plan/src/open_plan.rs:871`). Tests:
`a_low_pass_filter_drops_a_payload_past_its_limit_on_both_paths` and
`a_downsampling_rule_thins_a_burst_on_both_paths`
(`crates/wz-capi-c/src/session/coop_engine/tests/interceptors.rs`, in the simulated world),
`a_put_the_overwrite_rules_govern_is_heard_on_the_band_they_give_both_ways`
(`crates/wz-capi-coop/src/tests/traffic_rules.rs:416`). What follows is where the chains sit and why.

**What upstream does (1.10.2).**

- Each factory is asked once per transport, that is per face, for an ingress and an egress
  interceptor (`zenoh/src/net/routing/interceptor/mod.rs` @ `fn new_transport_unicast(`), and a
  multicast group for an ingress one (`zenoh/src/net/routing/interceptor/mod.rs` @
  `fn new_peer_multicast(&self, transport: &TransportMulticast) -> Option<IngressInterceptor>;`).
  A factory reads the face's links and authenticated ids there and
  installs nothing for a face its rule does not govern
  (`zenoh/src/net/routing/interceptor/downsampling.rs` @
  `if let Some(config_protocols) = &self.link_protocols {`).
- The face holds its ingress chain (`zenoh/src/net/routing/dispatcher/face.rs` @
  `pub(crate) in_interceptors: Option<Arc<ArcSwapOption<InterceptorsChain>>>,`) and its primitives
  the egress one (`zenoh/src/net/primitives/mux.rs` @
  `pub(crate) interceptor: ArcSwapOption<InterceptorsChain>,`). Both are rebuilt with a new version
  when the policy changes (`zenoh/src/net/routing/dispatcher/face.rs` @
  `InterceptorsChain::new(ingress.into_iter().flatten().collect::<Vec<_>>(), version),`).
- What an interceptor keeps is therefore the face's: a downsampling rule's last instant is one per
  face, and the per-keyexpr cache is the face's resource's, tagged with the chain's version.

**What wz has.** One chain per flow for every face (`wz-router-core/src/interceptor/mod.rs` @
`pub struct InterceptorChain {`), which reads the face per message through `InterceptorContext`:
the peer's zid, the name it authenticated as, the link's subject lent, and the key resolved against
the face's aliases. The policy is compiled by the open plan (`PolicyStatement::interceptor_config`).
The tokio session holds a chain slot per flow (`wz-runtime-tokio/src/session/mod.rs` @
`interceptors_egress: Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,`) and
judges a received record through the session core's one receive walk
(`wz-session-core/src/driver_loop.rs` @ `pub enum Admission {`). The router keeps the
per-(face, keyexpr) cache (`wz-runtime-tokio/src/router_forward.rs` @ `ingress_keyexpr_cache:`).

**Where the chains sit.**

- g1 holds one ingress chain for the session, built at the open from the policy and asked by
  `DirectSink::admit` with the face read per record (`ingress::chain_of`). g2 gives each link
  its own egress chain when the link is made, before its replay, as the link's gate in the session
  core (`SessionLinkActions::set_egress_gate`, installed by `LinkMaking::tell_made`). The gate is
  asked by every send of the link, the replay and the sends written from their parts included,
  with a key named by an id read as the literal the link declared. Both chains hold the ACL alone,
  and the open plan refuses the other kinds by `Security` (`open_plan::access_control_of`).
- What upstream keeps per kind (1.10.2):
  - Downsampling is the one kind with state. Each rule keeps the instant it last admitted
    (`zenoh/src/net/routing/interceptor/downsampling.rs` @
    `pub latest_message_timestamp: Mutex<std::time::Instant>,`), in an interceptor the factory
    makes per transport and per flow (`zenoh/src/net/routing/interceptor/downsampling.rs` @
    `Box::new(DownsamplingInterceptor::new(`), so there is one instant per (face, flow, rule).
    The rule's `interfaces` and `link_protocols` are read when the transport is made, and a face
    they do not name gets no downsampler.
  - The low-pass filter and the QoS overwrite judge or rewrite a message from its key, kind and
    size alone. Their only per-face state is upstream's keyexpr cache, which wz's chain does not
    need for its verdict (`Interceptor::intercept_cached` must answer as `intercept` does).
  - None of the three is installed on a multicast transport
    (`zenoh/src/net/routing/interceptor/downsampling.rs` @
    `fn new_peer_multicast(&self, _transport: &TransportMulticast) -> Option<IngressInterceptor> {`).
  - The QoS overwrite sets a message's priority, congestion control and express flag
    (`zenoh/src/net/routing/interceptor/qos_overwrite.rs` @
    `if let Some(e) = self.overwrite.express {`) before the message is scheduled on the transport
    (`zenoh/src/net/primitives/mux.rs` @ `if self.interceptor.load().intercept(&mut msg, &mut ctx) {`),
    so an egress overwrite decides the conduit the message rides.
- wz's interceptors keep the same: a downsampler's instant is a field of the interceptor
  (`wz-router-core/src/interceptor/downsampling.rs` @ `last_admitted: AtomicU64,`), so it is per
  chain, and `InterceptorConfig::build_chain` gives each flow a chain of its own.

**The seats.**

| kind | ingress | egress |
|---|---|---|
| downsampling | a chain of the face's own, in a column of its place, asked first | the link's gate chain |
| low-pass | the session's chain | the link's gate chain |
| QoS overwrite | the session's chain, its QoS carried by `Admission::DeliverWith` | the link's gate chain, its QoS carried into the send |

1. **Egress.** The link's gate chain is built from the whole `InterceptorConfig`
   (`build_chain(InterceptorFlow::Egress)`) in place of the ACL alone. The chain is the link's, so
   a downsampler's instant is the link's, which is upstream's per transport while a face holds one
   link. Once a face holds several links (e2), the chain moves to a column of the face's place and
   each link's gate holds a share of it, so the face's links share one instant as upstream's
   transport does. Before e2 that column would hold exactly what the link's gate holds, so it is
   not written before e2.
2. **Ingress.** Upstream asks the factories in a fixed order, downsampling first
   (`zenoh/src/net/routing/interceptor/mod.rs` @
   `res.extend(downsampling_interceptor_factories(config.downsampling())?);`), so the ingress chain
   splits without reordering: the face's own downsampling chain, built when the face is made and
   kept in a column of its place, then the session's chain of the ACL, the overwrite and the
   low-pass filter. Whether a rule governs the face (its link's protocol and interface) is read
   per message, as wz's downsampler reads it (`DownsamplingRule::governs_link`); that is
   upstream's verdict while a face's links do not change. One chain per face for every kind, as
   upstream holds, was the alternative. It is not taken here: the ACL's policy would be copied
   into every face (`AclPolicy` owns its `AclConfig`), and the split costs no face anything
   where no downsampling is stated.
3. **The egress QoS overwrite.** The gate answers more than admit or refuse: under
   `access-qos-overwrite` it answers refuse, admit, or admit with a QoS, and each send that asks it
   writes the message with that QoS. A send written from its parts takes the overwritten priority
   and express flag before it picks its conduit; an owned message is rewritten
   (`wz_router_core::interceptor::qos_overwrite::apply_qos`) before it is dispatched. A build
   without the feature keeps the gate's `bool`.

**Asked once per message.** With a downsampler on the chain, asking is no longer idempotent: a
second ask of the same message inside the rule's interval refuses what the first admitted. Upstream
asks once, before the message is scheduled, and a blocking send then waits in the transport's queue
with its verdict. Two sends of g2 ask more than once. A put that states an admission retry offers
each link on each pass (`SessionLinkActions::offer_push_qos`), and each offer asks; a `try_send`
a caller retries asks on each try. g3 makes the verdict the caller's: the first ask's answer goes
back with `Probed::NoRoom` and a later offer of the same message passes it in instead of asking.
`probe_push_qos` with `spent_push_qos` already asks once.

**Read at g3.**

- Upstream ends a pending current Interest at once when its egress refuses it
  (`zenoh/src/net/primitives/mux.rs` @ `face.reject_interest(interest_id);`), so the asker does
  not wait out its timeout. g2's gate consumes the Interest and ends nothing, which g3 changes
  with the same step.
- The cooperative engine has no door that replaces a policy while the session is open, so its
  chains keep the open's version and the keyexpr cache's versioning is not reached. A door that
  replaces a policy is a step of its own.

After g3 the ratchet's `interceptors` moves from `activate` to `forward` for `wz-capi-c`: the
feature names each engine's chains by the weak form, the cooperative one's with its four kinds, and
`wz_capi_c_config_get_acl_verdicts` reads the router core's access control. Read at g3: a downsampling
rule keeps one instant per transport and flow upstream (`downsampling.rs`, a
`DownsamplingInterceptor` from `new_transport_unicast`). The tokio session's chain is one link's,
and a peer node installs one on each face's session, so it agrees; the cooperative engine keeps
one per face on the way in and per link on the way out. The tokio router forwarder held one chain
for every face, so faces shared an instant; its downsamplers are now each face's
(`router_forward/face_rates.rs`).

The ratchet's `auth_pubkey` moves to `forward` the same way: each engine runs the method from what
the open plan read, and a cooperative session asks and presents the config's RSA identity.

### 3.5 T4q, QUIC on the cooperative engine for `wz-capi-c`

`wz-capi-c` names three of zenoh-c's switches here: `transport_quic`, `transport_quic_datagram` and
`transport_multilink`. None selects the tokio engine any more: each is in the ratchet's `forward`,
carried by whichever engine the build selects: the link of QUIC datagrams (q1), the join of a
second link (3.3, e2), and the wiring in `wz-capi-c` on the `tls/` link's plan (q2).

A cooperative session's `quic/` links share one UDP socket between a listener and the
connections it took. A call over one of them drives the whole endpoint, so it can take another
connection's input off the socket into that connection's stack. A read therefore steps a link
whose stack is due now with no wait on its socket (`LinkSupervisor::idle_wait`), as quinn wakes
a reader whichever task drove the connection.

**What upstream does (1.10.2).**

- **Two links, one scheme.** The streamed link and the link of datagrams alone are two crates,
  and both take the `quic` scheme
  (`io/zenoh-links/zenoh-link-quic_datagram/src/lib.rs` @
  `pub const QUIC_DATAGRAM_LOCATOR_PREFIX: &str = "quic";`).
  - With both features, a `quic/` locator whose `rel` reads `0` is the datagram link, and any
    other is the streamed one (`io/zenoh-link/src/lib.rs` @
    `#[cfg(all(feature = "transport_quic", feature = "transport_quic_datagram"))]`, the arm of
    `TryFrom<&Locator> for LinkKind`).
  - With `transport_quic` alone, `rel=0` is refused
    ("Cannot use unreliable QUIC without enabling the transport_quic_datagram feature").
- **Its dial and listener open no stream.** They are built with `.streamed(false)` and offer the
  legacy protocol `hq-29` alone (`io/zenoh-link-commons/src/quic/unicast.rs` @
  `client_crypto.client_config.alpn_protocols = vec![PROTOCOL_LEGACY.into()];`, the `else` arm
  under `// No streams: QUIC DATAGRAM`).
  - Each write is one datagram (`io/zenoh-links/zenoh-link-quic_datagram/src/unicast.rs` @
    `.send_datagram(Bytes::copy_from_slice(buffer))?;`), and each read is one.
  - A datagram longer than the read buffer is an error of the read.
  - The link is neither streamed nor reliable (`fn is_streamed` answers `false`, as does
    `IS_RELIABLE`), and its own locator is written with `rel=0`.
- **Its MTU is read once, when the link is made.** It is the connection's `max_datagram_size()`
  at that moment, or `QUIC_DATAGRAM_DEFAULT_MTU` when the connection has none
  (`LinkUnicastQuicDatagram::new`, "Zenoh Transport assumes calls to
  `LinkUnicastTrait::get_mtu` always yield the same value"). A later path discovery does not
  change it.
- **The TLS is the streamed link's.** It is the same `transport/link/tls` block and the same
  configurator.

**What the datagram link builds on.** The streamed `quic/` link (`wz-link-quic`, quinn-proto;
`wz-runtime-coop`'s `quic_link`) and the datagram companion of its `mixed_rel`:

- **What the companion already gives the datagram link.** A frame sent apart is sent whole on a
  datagram, with no length before it (`StreamSocket::send_apart`). A datagram read is handed to
  the link as a frame behind the length it came without (`wz-link-quic`'s `Cursor::Datagram`).
  The link keeps that carriage alive by its own clock (`StreamSocket::ms_since_apart`).

**q1, the datagram link: a QUIC connection whose every frame goes apart.**

The link stays a stream link of the stack it wraps (`StreamFlow`, placed by `PlacesStream`), as
the streamed `quic/` link is. What changes is which frames go apart: every class, not only
best-effort.

- **The carriage.** The session core gets a `QuicCarriage` (`wz-session-core/src/locator.rs`):
  either `Streams(QuicStreams)` or `Datagrams`. Its `offer()` is the streams' offer, or
  `[QuicAlpn::Legacy]` alone for `Datagrams`, as upstream's dial offers.
  - `wz-runtime-coop`'s `QuicLocator` holds a carriage where it holds streams now.
  - `QuicOpen::dial` and `listen` take one.
  - Its text is written `quic/addr:port?rel=0` for datagrams, as upstream writes the link's own
    locator.
- **The reader.** With the new feature `quic-datagram` of `wz-runtime-coop` (it implies `quic`),
  `quic/...?rel=0` and `quic-datagram/...` read as `Datagrams`.
  - `multistream` and `mixed_rel` beside `rel=0` are not read, as upstream's link of datagrams
    does not read them; a key no QUIC link honours is still refused.
  - Without the feature, `rel=0` stays `Unsupported`, as upstream refuses it without
    `transport_quic_datagram`.
- **The connection** (`wz-link-quic`). A connection of `Datagrams` offers `hq-29` alone and lets
  its peer open no stream, as upstream sets both counts to `0`
  (`io/zenoh-link-commons/src/quic/utils.rs` @ `self.0.max_concurrent_bidi_streams(0u8.into());`). Once its
  handshake is done:
  - its dialer opens no bidirectional stream;
  - it reads its MTU once, quinn-proto's `datagrams().max_size()`, and keeps it, as upstream
    caches `max_datagram_size()`; a connection whose peer takes no datagram ends the dial
    (`UnsupportedByPeer`), since none of its frames could leave;
  - `apart_mtu` answers that MTU, and every frame is sent by `send_apart`;
  - a read gives each datagram as a frame, the path the companion reads already.
- **The link** (`wz-runtime-coop/src/stream_link.rs`). `StreamSocket` gets `fn apart_only(&self)
  -> bool`, whose provided form answers `false`. A connection that answers `true` has every class
  carried apart:
  - `StreamFlow::apart_mtu(class)` answers the socket's MTU for `Reliable` too;
  - `link_mtu_for(Reliable)` answers that MTU, so the batch the open announces fits a datagram;
  - no batch of either class is length-prefixed;
  - both classes report the carriage's last word.
  
  The handshake's frames leave the same way, as upstream's link writes every frame on a datagram.
  `StreamEnds::Quic` names whether the connection is of datagrams, so the link reports
  `LinkKind::QuicDatagram` (neither streamed nor reliable) and its locators carry `rel=0`.
- **The cooperative crate.** `wz-capi-coop` gets `quic-datagram = ["quic",
  "wz-runtime-coop/quic-datagram"]`. Its `quic_tls` is the datagram link's TLS as well, one block
  for both, as upstream feeds them.

**Tests of q1.**

- `wz-link-quic`: a dial of `Datagrams` to a listener of `Datagrams` reaches Established.
  - Each frame crosses as one datagram, and the negotiated protocol is `hq-29`.
  - The MTU read at the handshake is the one `apart_mtu` answers afterwards.
  - A dial of `Datagrams` to a streamed listener whose offer has no `hq-29` is refused by ALPN.
  - CONTROL: the same pair of streams.
- `wz-runtime-coop`, the link over a socket that answers `apart_only`: both classes are
  carried apart, at its MTU, with no length prefix. The reader reads `rel=0` and `quic-datagram/`
  as `Datagrams` and writes them back with `rel=0`. A build without `quic-datagram` refuses
  `rel=0` (`Unsupported`), and `rel=0` beside a key no link honours is refused.
- `wz-capi-coop`, over the host's sockets: two sessions joined by a `quic/...?rel=0` link
  exchange puts both ways, and the listener's endpoint is answered with `rel=0`. A put longer than
  the MTU arrives in fragments. CONTROL: the same pair over the streamed `quic/` link.

**q2, `wz-capi-c`, on the `tls/` lane.**

- `transport_quic = ["wz-capi-core?/transport_quic", "wz-capi-coop?/quic"]`.
- `transport_quic_datagram` = the same, with `"wz-capi-coop?/quic-datagram"`.
- `coop_engine.rs`'s host links are wrapped in the `quic/` links beside the `tls/` channel, as
  `wz-capi-pico`'s `coop_host::with_quic` wraps its own. They are made of the TLS material the
  plan read, through `quic::quic_tls`, and a material that cannot make the QUIC TLS refuses the
  open as `TlsMaterial`.
- The two leave `tokio_only` and move to `forward` in the ratchet.

Tests of q2, through `z_open`:

- a client that trusts the peer's certificate reaches it over `quic/` and over
  `quic/...?rel=0`, and its put arrives;
- a client that trusts another root is refused;
- a build without `transport_quic_datagram` refuses a `rel=0` endpoint by its key, and one
  without `transport_quic` refuses `quic/`.

### 3.6 T6, what runs on which engine while the tokio-only capabilities wait

The tokio engine's own capabilities, read off the manifest (`wz_config.py`'s
`tokio_only_features`, the features whose closure turns `engine-tokio` on): none but the
engine's own feature. `gossip`, `multicast-transport`, `transport_quic` and
`transport_quic_datagram` left the list first, and `router-node` last, at T5's R8d
(`docs/design/router-on-coop-engine.md`), so the whole of `wz-capi-c`'s default runs on the
cooperative engine (`wz_config.py --default-on-engine c coop`). What still waits, one line each:

- C1cc runs its C consumers and every interop leg on the drop-in built on the cooperative
  engine (`scripts/run-ci.sh`, `_runci_build_capi_c_for_oracle C1cc coop`), the session-roles
  legs (a router opened), the scouting and gossip legs (a router found, a hub's introductions)
  and the node-clock leg (a router's clock) among them.
- `capic-router-node`, `capic-default` and `statement-capic-shm-arm` hold `router-node`: they
  moved at the router's swap, which took `capic-router-node-coop`, the build that stood beside
  `capic-router-node`, in its place.
- `capic-client`, `capic-client-small`, `capic-scout`, `capic-peer` and `capic-default-lean`
  are built on `os-host`: their tokio forms went at T6 and their cooperative twins took their
  names. A build of `wz-capi-c` with `engine-tokio` and without `router-node` is refused by name
  (`src/lib.rs`), and `wz_config.py` chooses a zenoh-c build's engine by its router node (the
  `[engine]` rule of `deploy/wz-config.toml`). A library without `router-node` refuses
  `mode: "router"` (`Z_EINVAL`) by the open plan's `refuse_unrouted_router`, as `wz-zenoh`
  does on both engines.
- The zenoh-ext families (`crates/wz-capi-c/src/zenoh_ext.rs`, `fetching.rs`) build on either
  engine. C1cc runs their three legs on the cooperative build against the published archive
  (`unstable-shm`); C1ce runs them on the tokio build of the `unstable` arm until its build
  moves with the default.
- The engine pair's cells (`deploy/engine_swap_perf.json`, swap `zenoh-c-client-peer`) were read
  by `scripts/pico-compare.sh parity c-engines` (arm P `engine-tokio`, arm W `os-host`, each with
  `peer`, `interest-answer` and `concurrent-reads`) on the measuring host, round trips timed in
  nanoseconds, before the case move of T6: every cell won (run
  `host-c-engines-20261212T005330-25`). The arm and its board went with the tokio client build,
  which no longer builds.

### 3.7 T9, the REST bridge, the storage host and configuration hot reload

Upstream writes the REST plugin and the storage manager over the zenoh API's `Session`
(`plugins/zenoh-plugin-rest/src/lib.rs` @ `fn app(session: Session) -> Router {`), so these move onto
`wz-zenoh`'s session on the cooperative engine (T7), not onto the engine's port directly.

What the cooperative engine lacks for them, one item each:

1. the router role (T5): carried, `wz-zenoh`'s cooperative open takes `mode` = `"router"` as a node
   (`docs/design/router-on-coop-engine.md`, R9);
2. the admin space, its reading half (`@/<zid>/**` answered by the engine) and its writing half
   (a put under `@/<zid>/<whatami>/config/**`): both now stand, the reading half in
   `wz-capi-coop`'s `admin_space` and the writing half in its `admin_space::config` for zenoh-c's
   cooperative open and in `runtime_admin` for `wz-zenoh`'s, so what is left of this item is the
   plugins' records of (b);
3. a binding of `StorageService` that names no engine (the open question of T1), since
   `RuntimeStorageManager`, `StorageService` and the storage's garbage collector are bound to the
   tokio `Session` and to `tokio::spawn`;
4. a change at run time: the policy, the connect list and the router's link weights are the
   engine's at its open, and nothing replaces them on a session that stands.

The order:

- (a) once `wz-zenoh`'s cooperative session carries a get, `wz-rest` moves onto it (its query,
  put and delete, and the event stream over a subscriber's callback);
- (b) once the admin space is the engine's, the bridge's `rest` plugin record moves onto it;
- (c) once T5 and the storage binding stand, the storage host and the hot reload
  (`adminspace-config-hotreload`, `config-mutate-runtime`) move, and `wz-ap-demo` with them.

Where (a) stands: `wz-rest` serves a `wz-zenoh` session (`serve(session, addr)`), its get, put,
delete and event stream are the API's, and its manifest names no engine: the program that opens
the session chooses it, and the crate's own tests open theirs on the cooperative engine; the
`wz` facade's `rest-http-bridge` carries the marker that has the tokio engine's plugin registry
report `rest` while a build carries that engine.

Where (b) stands: under `adminspace-plugins-handlers` the bridge is the started plugin `rest` of
its session's node while its accept loop runs (`crates/wz-rest/src/admin.rs`,
`Session::start_plugin` before the first accept, `stop_plugin` when the loop returns or is
dropped), so the API's admin space lists it and answers `status/plugins/rest/{version,port}` with
what it answers (`crates/wz-zenoh/src/api/plugins.rs` @ `pub(crate) fn records(`), as upstream's
node answers the REST plugin's `adminspace_getter`. The host-held record that a tokio node folded
(`RestAdmin`, `serve_with_admin`, `serve_on_with_admin`) is gone with that host, and
the bridge's system test asks the bridge's own node, so `wz-rest` names `wz-runtime-tokio` and its
test support nowhere.

Where the hot reload of (c) stands: upstream reloads a plugin through its configuration alone. A
write below `plugins/<name>`, by the admin space's `config/**` or by the application, is put to
the started plugin `<name>` with the document before and after (`config_checker`), which applies
it, answers another document or refuses, and a refused write does not land
(`zenoh/src/net/runtime/adminspace.rs` @ `config.set_plugin_validator(Arc::downgrade(&admin));`).
`wz-zenoh` does the same on either engine under `plugins`: the runtime admin space hangs the
check on the node's configuration, and an application starts a plugin by
`Session::start_plugin` (`internal::plugins::RunningPluginTrait`), where upstream's plugins
manager starts one from the configuration. The storage host's own plugin
(`wz_storage_host::plugin::StorageManagerPlugin`) applies the storage manager's document
difference (`wz_storage::storage_plugin_config::diffs`) to a `HostedStorageManager` kept on a
thread of its own, since a volume need not be `Send`. wz's storage intents (`storage-add`,
`volume-add` and their removals) reach it as the writes of that document the runtime admin space
makes of them (`write_storage_intent`), the one reader of the space's `config/**`. The plugin
answers its part of the admin space, `status/plugins/storage_manager` (its version, each
registered volume's path and body, each hosted storage's config), as the tokio manager's
`admin_status_leaves` reports it, from what the manager's thread leaves after every step
(`RunningPluginTrait::adminspace_getter`), and the space lists each volume beside the manager
(`PluginControl::plugins_status`), as upstream's lists the plugins a plugin runs. The plugins
manager is (b)'s.

Where (b)'s plugins manager stands: under `plugin-dynamic-loading` a `wz-zenoh` node loads the
plugins its `plugins` section names from libraries, on either engine, as upstream's runtime loads
them (`zenoh/src/api/loader.rs` @ `pub(crate) fn load_plugins(`): a plugin's `__path__`, or its
name looked up in `plugins_loading/search_dirs` when `plugins_loading/enabled` is on, the ABI
gate of `wz-library-abi` at the library's entry, a `__required__` plugin that does not load
refusing the open, and each later change below `plugins` retried for every plugin that does not
run, as upstream's admin space brings the manager to each change it is told of
(`crates/wz-zenoh/src/api/loader.rs`, `Libraries::apply`; the change reaches it as an observer of
the node's configuration), and put to one that runs before it lands, which takes it, refuses it or
answers with another document (`crates/wz-zenoh/src/api/library_plugin.rs`,
`LibraryPlugin::config_check`). The admin space reports each such plugin beside the ones the
application starts, with what it states of itself. The tokio host's library plane, and with it its `--plugin`,
`--plugins-loading` and `--plugin-search-dirs`, is gone: the cooperative storage host takes the
section in `--plugins` and the two `plugins_loading` keys in zenohd's own `--cfg`, and Layer C1bp
runs its legs against that node.

`wz-mesh-client` opens its own session, so its manifest names the cooperative engine, and so does
`wz-integration-tests`' line for the zenoh crate that Layer E7m and the zenohd REST leg open their
sessions from. The zenoh crate runs the tokio engine where a build turns both on, so E7m holds what
its build resolved (`zenoh::FEATURES`), not what the manifests say.

Where item 3 stands: `StorageService` is `wz-storage`'s (`storage_service`), `no_std` with `alloc`,
written once over a seam any session implements (`StorageHost`: the capture's and the answer's
declarations, which of the session's refusals reached no wire, and the stamp of a sample that
carries none), and its data is shared under the platform's lock (`wz_platform::sync::Lock`), so it
names no engine. The binding's home is therefore `wz-storage`, which answers the open question of
T1. The tokio `Session` is one host (`wz-runtime-tokio/src/storage_service.rs`), and its digest
publisher, aligner and garbage collector take the same shared state. The Rust API's session is the
next host, in a crate of its own above `wz-zenoh` and `wz-storage`.

### 3.8 T7, what `wz-zenoh`'s cooperative arm does not carry yet

This is read off the cooperative `SessionApi` arm (`crates/wz-zenoh/src/api/session.rs`, `impl` for
`Engine::Coop`) and off the features that still reach `wz-capi-core`. The doors refused without an
engine in `crates/wz-zenoh/src/lib.rs` hold none that only the tokio engine carries. The default moves to
`engine-coop` when every row but the router's is done. Rows are listed largest first. Each row
lands alone. A row added now takes a name, lowercase words joined by `-`, not the next number,
which another lane takes in parallel (`scripts/lib/doc_rows.py`). The open rows, at the end, are
the one list of what the default's move waits on: the lane that pays a row closes it in the
commit that pays it.

| # | what | on the cooperative arm today | owner | state |
|---|---|---|---|---|
| 9 | where the listeners are reached (`info().locators()`) and the transports (`info().transports()`, `links()`) | an empty list, so a port named 0 could not be told | this lane | done: `host-locators` lists each port as bound, a port named 0 by the port the stack chose and an unspecified address by the host's addresses without loopback, as upstream lists them after binding (`zenoh/src/net/runtime/orchestrator.rs` @ `fn print_locators(&self) {`); the faces come from the connectivity snapshots |
| 1 | `declare_publisher` | refused as not carried | this lane | done: the write filter of the subscribers on the publisher's links, its Interest asked as the tokio arm asks it (one reading, `port_glue::interest_ask`); the data goes by the put path's door |
| 2 | TLS and QUIC links | `transport_tls` and `transport_quic` reach `wz-capi-core` alone | the QUIC lane, then this lane | done: `transport_tls` and `transport_quic` turn on the cooperative `tls/` and `quic/` links (`wz-capi-coop/tls-rustls`, `wz-capi-coop/quic`), made of the one `transport/link/tls` block upstream reads (`root_ca_certificate`, `listen_certificate`, `listen_private_key`, `connect_certificate`, `connect_private_key`, `verify_name_on_connect`, `enable_mtls`); the listener's half is read only where a `tls/` or `quic/` listener is stated, and refused there in upstream's sentence (`coop_engine/links.rs`, `material`); where the session's `tls-material-at-link` policy is on, as the `zenoh` original states it, a file is read where upstream reads it, a listener's when it binds and a dial's when it dials, so a missing root fails that dial and leaves a peer open (`a_dial_that_cannot_verify_its_listener_is_refused_and_a_peer_of_it_opens`, `a_listener_of_material_that_does_not_make_it_refuses_in_upstreams_words`); `a_put_and_a_get_pass_over_a_link_of_the_documents_material` |
| 20 | the links of the families beside IP's (`unixsock-stream/`, `vsock/`) | no such feature: the endpoint is refused by its scheme, though upstream's default carries `transport_unixsock-stream` | this lane | done: `transport_unixsock-stream` and `transport_vsock` turn on the host's Unix-domain stream links (a POSIX host) and vsock links (Linux) beside the host's links, their sockets placed as the host's own stream links (`coop_engine/links.rs`); the tokio engine carries `unixsock-stream/` in its own default and no `vsock/`, and neither feature reaches it (A6); `a_unixsock_stream_link_carries_a_put_where_the_build_has_it`, `a_put_crosses_a_vsock_link_each_way` (`bx vsock-loopback`), and each one's refusal in a build without it. `transport_ws`, `transport_serial` and `transport_unixpipe` lay the `ws/`, `serial/` and `unixpipe/` links over the same stack, as `wz-capi-c`'s cooperative session composes them |
| 3 | shared memory | refused at the open; promoter, transport and bytes are tokio-only | the shared-memory lane | done: a document that enables it opens, read through the process's reader or the clients the application gave; a put, a publisher's put, a query value and a reply that are buffers go as their descriptors to a peer that negotiated it and as their bytes to any other, a put to all of its faces or none among them, and a large one is copied into the session's provider from the threshold for each message the document lists (`port_glue::put_buffer`, `query_glue::shm_buffer_of`, one reading for both engines); `coop_engine::tests::shared_memory` (6) and `wz-capi-coop`'s `tests::shared_memory` |
| 4 | `declare_querier` | refused as not carried | the scouting lane | done: a querier is an id the engine holds nothing for; each get of it is the session's get with the querier's destination, links and target, and its undeclaration ends its gets by their owner |
| 5 | matching listener and status | refused as not carried | this lane | done for a publisher's key: the engine's listener and status on the key (`key-matching-listener`), the destination read as upstream reads it; a querier's on the queryables of its key with row 4 |
| 6 | admin space (`runtime_admin`) | tokio-only | this lane, split with the admin bridge lane where they overlap | done but for `plugins`, which is the admin bridge lane's: `engine-coop` turns on the engine's own space (`wz-capi-coop/admin-space`), which a session whose document enables `adminspace` declares on `@/<zid>/<whatami>/**` and answers, its `linkstate` leg among the rest, under the read permission, the metadata and the document its configuration holds at each query (`AdminSpace::answer_stated`, `runtime_admin::statement_of`), the `config` leg the whole document on both engines; the `config/**` writes are `runtime_admin`'s on either engine; the root's `plugins` is `null` on both engines, and the plugins a host supplies (`AdminStated::plugins`) follow with the bridge's record, 3.7 (b); `a_peer_answers_its_runtime_admin_space_under_its_own_role`, `a_peer_without_the_read_permission_answers_its_admin_space_nothing`, `the_config_of_a_peer_is_written_through_its_admin_space`, `a_peers_admin_space_answers_its_root_and_reads_its_config_at_each_query` |
| 7 | `zenoh::scout` | refused: no engine to scout with | the scouting lane | done: a survey on the group, the interfaces and the hop limit the configuration states, on a thread of its own until the scout is dropped |
| 8 | the node's clock and the interception source (`unstable`) | no clock, no routing record, interception a no-op | the QoS and clock lane | done: a role `timestamping/enabled` names lends the engine's node clock as the session's (`Session::hlc`) and its timestamp source reads it, reached for each use without keeping the engine standing; the engine routes for its one session, so the session records the routing of what it sends itself, and no node beside it records an interception (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `fn route_data(`); `a_session_whose_role_stamps_lends_the_engines_clock`, `the_clock_a_session_stamps_with_is_the_engines` |
| 10 | namespace | refused at the open | the scouting lane | done: `routing-namespace` prefixes what the session sends and strips what it hears |
| 11 | a publisher's QoS overwrite (`qos/publication`) | refused by key | the QoS and clock lane | done: the open's compiled rules give a put, a delete and a publisher the first rule's settings that includes the key, the others said, through the one mapping both engines read (`port_glue::publisher_qos_overwrite`; `zenoh/src/api/session.rs` @ `pub(crate) fn get_publisher_qos_overwrite(&self, key_expr: &keyexpr) -> PublisherQoSConfig {`); `a_put_is_given_what_its_key_is_configured_with`, `a_put_reaches_a_subscriber_with_the_qos_its_key_is_configured_with` |
| 12 | the `tracing-instrument` spans of the runtime and its close | tokio-only | this lane | done: one carrier below both engines (`wz-platform/src/caller_span.rs`), which the facade's `tracing-instrument` turns on; the read task, the keep-alive thread, the autoconnect, the router's offloaded sends and a scout run in the span current where they are started, and the facade's close in its caller's, as upstream's spawns and close carry it (`commons/zenoh-task/src/lib.rs` @ `let future = tracing::Instrument::instrument(future, tracing::Span::current());`); `a_session_opened_in_a_span_calls_back_and_closes_in_it_exactly_when_the_feature_is_on` holds both engines to it |
| 13 | the tests: `session.rs`'s tests module, four of `config.rs`, the scouting tests | built with `engine-tokio` alone | this lane | done: the legs `zenoh:api::session::tests:::393d45d5` (173 tests), `zenoh:api::config::tests:::393d45d5` (12) and `zenoh:files:::9c18b97a` (the scouting tests of `tests/system/`) run them on the cooperative engine, built with no default features and with the group's `udp/` links, the key ids, `unstable` and `internal` |
| 14 | `mode` = `"router"` | refused | R9 of `docs/design/router-on-coop-engine.md` | done: `engine-coop` turns on the engine's router (`wz-capi-coop/router`), a router opens as a node whose session is the router's local face, its open held for `scouting/delay`, and a peer or a client that keeps its south apart and fits a node opens as one; what a node's router does not carry (a multicast group) is refused by name, a router opens under every `key-wire-form` with the member's key ids or without them, and the role itself is refused only by a build that carries no node (`refuse_unrouted_router`); `a_router_routes_a_put_and_a_get_between_two_clients`, `a_routers_own_entities_meet_its_clients`, `a_router_routes_a_key_named_by_its_id_between_two_clients`. Z8's reading on this engine is R9's arm, not part of this table's close |
| 15 | user-password and public-key authentication (`transport/auth/usrpwd`, `transport/auth/pubkey`) | refused by key: `engine-coop` turns on neither of `wz-capi-coop`'s `auth-usrpwd` and `auth-pubkey`, which the tokio arm's `wz-capi-core` carries in its default features | this lane | done: `engine-coop` turns both on; `api::session::coop_engine::tests::auth::` holds a listener's dictionary to the clients it admits, and an identity to the links that present it |
| 16 | compression (`transport/unicast/compression/enabled`) | refused at the open, naming `transport-compression` (`wz-capi-coop`'s `PlannedOpen::of`) | this lane | done: `engine-coop` turns on `wz-capi-coop`'s `transport-compression`; `api::session::coop_engine::tests::compression::` holds a put across a link that one or both ends compress |
| 17 | multilink (`transport/unicast/max_links` above one) | refused at the open, naming `transport-multilink` (`wz-capi-coop`'s `PlannedOpen::of`) | this lane | done: `engine-coop` turns on `wz-capi-coop`'s `transport-multilink`; the router build it carries joins a peer's later links to the face of its first and routes them as that face's (S4 of `docs/design/coop-multilink-face-locks.md`), and the session's `link-admission` lets a link to a node it holds through to that join where both ends admit more than one; `api::session::coop_engine::tests::multilink::` (`unstable`) holds a second link to a peer to the transport the first brought up, and to a refusal where one link is admitted |
| 18 | gossip (`scouting/gossip`) | a document that states it is refused (`OpenRefusal::GossipNotInBuild`); decision Q7 makes it an opt-in the engine starts | a651 | done: `engine-coop` turns on `wz-capi-coop`'s `gossip`; `api::session::coop_engine::tests::gossip::` holds two peers of one hub introduced by it, none with the hub's gossip off, and a target that names clients refused in upstream's words |
| 19 | the interceptors: access control, downsampling, quota and the QoS overwrite of `qos/network` | a document that states a traffic policy is refused (`EngineCarries::interceptors`) | af70 | done: `engine-coop` turns on `wz-capi-coop`'s `interceptors`, `access-downsampling`, `access-quota` and `access-qos-overwrite` (`crates/wz-zenoh/Cargo.toml`), one test of each against upstream's behaviour (`coop_engine/tests/interceptors.rs`); the all-or-none promise is made through each face's egress gate (below), so the interceptors take `wz_atomic_tx` out of no build, in either form of the locks: each face's own send place, or the session's lock where every face is sent under it (`crates/wz-capi-coop/build.rs` @ `if set("CARGO_FEATURE_ATOMIC_TX") && set("CARGO_FEATURE_LISTEN") {`, `atomic_on_links`); `tests::atomic_tx::through_the_gate::` holds both forms, the one-lock form in its own leg under `WZ_COOP_VALUE_LOCKS=off` |
| 21 | the NICs a link's local address sits on (`LinkSubject::interfaces`), which a rule narrowed by `interfaces` and a link's facts read | `None` on every link, and no group subject: a rule narrowed to one NIC applies on all of them | this lane | done: each link keeps the NICs its stack names for its local address from its making (`wz-capi-coop/link-interfaces`, which `interceptors` and `unstable` turn on here), the addressless families state upstream's answers and a group member's link names none (`docs/design/coop-link-nics.md`, i1 to i6); `a_rule_narrowed_to_the_loopback_nic_governs_a_put_over_loopback_alone`, and with `unstable` `a_link_over_loopback_lists_the_nics_its_stack_names`. A group's own subject is that note's section 5 |
| 22 | the socket keys of an endpoint and of a link kind (`tcp/...#so_sndbuf=...;so_rcvbuf=...`, which `DEFAULT_CONFIG.json5` documents; `transport/link/tcp/so_sndbuf`) | the endpoint is refused by its `#config` part, and the document's keys are read and applied nowhere | the socket keys lane | done for the two buffers of a `tcp/` and a `tls/` link (3.10, r1 to r4): `a_listeners_socket_takes_the_documents_buffers_under_its_endpoints` (`wz-zenoh`) and `a_peers_listener_takes_the_configs_buffers_under_its_endpoints` (`wz-capi-c`) read a session's listener back from the kernel, `a_dial_of_a_kinds_layer_sizes_its_sockets_beneath_the_endpoints_own` each dial; and for `iface`, `bind` and `dscp` of those two, `udp/` and `quic/` (3.10, `link-socket-place`); the QUIC keys are a row of its table |
| 23 | zenoh-ext's advanced publisher and subscriber (the `zenoh-ext` crate) | `crates/wz-zenoh-ext` carries both over this arm, re-exported as `wz::zenoh_family::zenoh_ext` (`zenoh-ext-advanced`), and the demo's `advanced_publish` and `advanced_subscribe` play on it | af33 | done but for the items section 5 of `docs/design/zenoh-ext-on-the-session-engine.md` leaves out |
| 24 | the `ws`, `serial` and `unixpipe` links | the host links carry `tcp` and, with `transport_udp`, `udp` (`api::session::coop_engine`, `mod host`) | this lane | done: `transport_ws`, `transport_serial` and `transport_unixpipe` lay the `ws/`, `serial/` and `unixpipe/` links over the host's stack (row 20, `coop_engine/links.rs`), held in `tests/system/files/links.rs`: `a_ws_link_carries_a_put_where_the_build_has_it`, `a_serial_wire_carries_a_put_where_the_build_has_it` (a pty pair), `a_unixpipe_link_carries_a_put_where_the_build_has_it`, each a refusal in a build without its link, and `a_unixpipe_listener_makes_its_fifo_with_the_documents_mode`; a serial frame is lent the room its stuffing seals it in (`a_serial_link_writes_the_frame_of_a_batch_handed_over_as_bytes`) |
| 25 | a multicast group session, and zenoh-ext's group | refused at the open | this lane | done: a session joins each UDP group its document listens on beside its unicast links, each member a multicast transport (`coop_engine::group`: `two_members_of_a_group_hear_each_others_puts_as_two_peers_over_a_link_do`, `a_member_is_a_multicast_transport_from_its_beacon_until_its_close` with `unstable`; a group to dial refused in upstream's words, and a listened group by name in a build without `transport_udp`); zenoh-ext's group (`zenoh_ext::group`) is the group the C ABIs join over the session's engine (`wz_ext_pubsub::group::HostedGroup`): `two_members_of_a_group_see_each_other_and_the_greater_id_leads`, `a_member_that_leaves_is_told_as_its_lease_running_out`, `a_member_or_a_group_named_by_a_wildcard_is_refused_in_upstreams_words` |
| log-sink | the library's own log handed to a sink the program sets (`zext_log_set_callback`, `zext_log_set_level`) | not carried: the capability's ABIs are the core's and the pico ABI's (`deploy/wz-config.toml`), `wz-capi-core` carries its name alone, and `wz-capi-c` has no feature of it | a99e | closed by the coordinator's decision of 2026-12-07, not carried: the Windows build of the pico C ABI runs on the cooperative engine alone and the tokio engine is leaving; `the_tokio_engine_build_advertises_no_log_sink` (`crates/wz-capi-c/src/abi.rs`) |
| client-lookup | a client that states no endpoint and scouts opens to the first node that answers, as upstream's `connect_first` does (`zenoh/src/net/runtime/orchestrator.rs` @ `if self.connect(&hello.zid, &hello.locators).await {`); a wz key, off by default, has the client look again once it loses that node, where upstream's does not | the session opens and dials nothing (`wz_capi_coop::scout::scouted` starts no scouting for a client); `wz-capi-c` holds a lookup of its own (`session/coop_engine.rs`, `mod lookup`) | ae8b | done: the lookup is the first dial of the dial role's walk in the engine (`wz_capi_coop::look_up`, `CoopConfig::dial_from`, `DialFrom::LookedUp`), its sockets of the ABI's platform (`LookupPort`) opened in a place of the session's arena as each look begins and let go of as it ends, so no build holds a scouting socket between looks and a look after the open takes no heap (`a_walk_that_looks_its_node_up_again_allocates_nothing`); each link to the node is dialled for its zid; `wz-capi-c`, the zenoh crate and the pico ABI each hand the engine a look and keep no lookup of their own; after a loss the walk looks again under the `lookup-after-loss` policy, on in the zenoh-pico original as its reopen scouts again, off in zenoh's and zenoh-c's (`a_client_looks_again_once_it_lost_its_node_under_the_policy`, `a_lost_node_is_looked_up_again_and_the_one_that_answers_then_opened_to`) |
| quic-endpoint-material | a `quic/` endpoint's own certificate keys (`root_ca_certificate_*`, `listen_*`, `connect_*`, `enable_mtls`, `verify_name_on_connect`, `close_link_on_expiration`) | refused by the key (`endpoint_tails.rs`, `Reads::acted_on`), where the tokio arm and upstream read them (`io/zenoh-link-commons/src/quic/utils.rs` @ `let tls_server_client_auth: bool = match config.get(TLS_ENABLE_MTLS) {`); a `tls/` endpoint's are carried (`secure_material::endpoint_tls`) | the transfer lane | done: the open lays each endpoint's keys over the session's for `tls/` and `quic/` alike (`secure_material::endpoint_tls`), and a dial or a listener of `quic/` is made of its endpoint's (`wz_capi_coop::quic::HostQuic`), held over the public open by `a_secure_link_is_made_of_the_material_its_endpoint_states`, `an_endpoints_own_switches_are_its_links` and `an_endpoints_own_material_that_does_not_make_it_refuses_in_upstreams_words` |
| quic-endpoint-tuning | a `quic/` endpoint's `initial_mtu`, `mtu_discovery_interval_secs` and `segmentation_offload` | refused by the key, where the tokio arm and upstream read them (`io/zenoh-link-commons/src/quic/utils.rs` @ `if let Some(v) = config.get(QUIC_INITIAL_MTU) {`) | the transfer lane | done: the three stay in the text the host dials or listens on, which reads them into the connection's config (`wz_link_quic::QuicTuning`) and refuses a value in upstream's words, held over the public open by `a_quic_endpoint_says_how_its_connections_are_tuned`; `segmentation_offload` is read and judged and changes no send, as a connection here hands its socket each datagram apart |
| endpoint-socket-place | `iface`, `bind` and `dscp` of a `tcp/`, `tls/` or `quic/` endpoint, `bind` and `dscp` of a `udp/` one | refused by the key, where the tokio arm and upstream's links read them; the keys, link by link, are the table of 3.10 | the C ABI lane | done under `link-socket-place` (3.10): `a_sessions_sockets_are_placed_as_its_endpoints_state` (`wz-zenoh`) and `the_sockets_of_a_link_are_placed_as_their_endpoints_state` (`wz-capi-c`) read a session's sockets back from the kernel, `a_quic_links_sockets_are_placed_as_their_endpoints_state` (`wz-capi-coop`) a `quic/` link's |
| udp-reliable | a `udp/` endpoint that asks for reliability (`?rel=1`), QUIC with its protection off (`io/zenoh-links/zenoh-link-udp/src/unicast.rs` @ `LinkUnicastQuicUnsecure::connect(&endpoint).await`) | refused, and refused by this crate's tokio arm too: no feature of it turns on `transport-link-udp-reliable`, which the facade and the demo alone name | the C ABI lane, after endpoint-socket-place | open; T7 does not wait on it, T9 does: `wz-runtime-tokio` holds the one body |
| quic-datagram | a `quic/` endpoint on datagrams (`?rel=0`), which upstream's default build carries (`transport_quic_datagram`) | the engine has the link (`wz-capi-coop/quic-datagram`) and no feature of this crate turned it on, where the tokio arm carries it in every build | this lane | done: `transport_quic_datagram` turns it on; `a_put_and_a_get_pass_over_a_quic_link_on_datagrams` |
| callback-wait | a blocking wait inside a callback (a get's replies received in a subscriber's), which upstream's handlers refuse nowhere (`zenoh/src/api/handlers/fifo.rs` @ `self.0.recv().map_err(Into::into)`) and the tokio arm answers | refused by name, a reply that has already come among the rest; the owner pool had the mark a waiting callback needs (`OwnerPool::block_here`) and no door of this crate raised it | the get lane | done: what has arrived is given, a wait marks its owner (`wz_capi_coop::mark_wait_in_callback`), and one that would leave none to read is refused with how many may wait (section 1.3, row 3, and after the three conditions below): `replies_waited_for_in_as_many_callbacks_as_there_are_workers_and_one_more_arrive`, `a_reply_waited_for_in_its_own_links_callback_ends_at_the_gets_timeout`, `the_callback_that_would_hold_the_last_receive_buffer_is_refused_its_wait` |

The row `callback-wait` is section 1.3, row 3 (the per-face drive, carried by the bounded
callback pool of section 6, decision 4), one piece of work for both C ABIs and
`wz-zenoh`. It is done on `wz-zenoh` (`coop_engine`, `callback-waits`), and what a wait inside a
callback answers is listed after the three conditions below. Upstream calls callbacks on
two receive workers (`commons/zenoh-runtime/src/lib.rs` @ `#[param(worker_threads = 2)]`). Its
query timeout runs on another runtime, and it answers its own queryables on the caller's thread.
Agreed with the owners of 4.1 and 4.4, the pool's readers are taken from the owner pool of 4.4
when they are needed. The pool is min(CPU, 16) wide, `READ_TEAM` where the core count is not
known, and a spare owner takes the other faces of an owner that is stuck. A client-only session
reads with `READ_TEAM` readers on the leaders' seat. Three conditions hold:

- (a) Owners exist only under the `wz_owners` cfg: `concurrent-reads`, `read-team`,
  `threads` and `listen` or `group`, and not `wz_one_lock`. A build with one lock or one
  reader refuses at the open a session that needs a callback to wait. This is D4's refusal at the
  open, and only for those builds.
- (b) The owner pool gives a mark that its owner blocks. It is a guard taken at the place that
  refuses the wait today, so that the pool hands the owner's other faces to a spare owner while
  the callback waits.
- (c) An undeclaration does not wait for a callback of its entity that runs on another thread.
  It waits only where it is asked to, as upstream's does (`zenoh/src/api/subscriber.rs` @
  `if self.wait_callbacks {`, `false` by default). Done on `wz-zenoh`: the arm undeclares
  detached (`undeclare_entity_detached`), and `wait_callbacks` waits on the entity's sync group.
  The test is `an_undeclaration_returns_beside_its_blocked_callback_unless_it_waits_for_callbacks`.
  Its control waits with `wait_callbacks`.

What a callback that blocks without saying so holds (a program's own channel, lock or sleep), on a
POSIX host:

- Its own link, and the other links and the timers of the receive runtime for 20 ms at the most.
  The worker it holds is the one that waited for the runtime's input, and tokio wakes no other for
  one task (`src/runtime/scheduler/multi_thread/worker.rs` of tokio 1.54.1, `should_notify_others`
  and `transition_from_parked`), so a thread that runs no callback does
  (`crates/wz-zenoh/src/api/receive_watch.rs`). Without it nothing was read until something else
  woke a worker.
- That holds while fewer such callbacks than the runtime's workers block, 2 unless `ZENOH_RUNTIME`
  names them. With every worker inside one, the links are read again once one of them returns.
- The thread looks every 10 ms while callbacks are called and sleeps after a second without one. A
  callback pays one load.
- A program that needs 0 ms in place of 20 would need the runtime's input waited for on a thread of
  its own, or each turn handed its worker (`block_in_place`). Both cost every message a thread's
  wake, so neither is built, and no switch names them.
- A program that turns its session itself (`for_driver`) runs it on its own runtime, which nothing
  here watches.

What a blocking receive inside a callback answers (`wait_for`, `wz_capi_coop::mark_wait_in_callback`):

- What has arrived is given at once, wherever the call is made.
- With nothing arrived, a callback on an owner of the pool marks that owner and waits. Its other
  faces go back to the session's seat, which gives them to another owner or reads them, and the worker of the receive runtime it runs on is replaced
  (`tokio::task::block_in_place`), so more callbacks may wait at once than upstream's two workers.
- A get whose replies only the callback's own link brings ends at its timeout with the timeout reply.
  Upstream's does the same, because its timeout runs on another runtime than its receive
  (`zenoh/src/api/session.rs` @
  `tracing::debug!("Timeout on query {}! Send error and close.", qid);`). It does not hang.
- Every owner may wait at once, a pool's only one among them: the session's seat reads on.
- A wait that would hold the last receive buffer the session's links share is refused the same way.
  The number is the build's limit, one less than its buffers. Upstream's callbacks past its two
  workers would all wait for their timeouts.
- A callback in a turn no owner makes (a driver of the program's, the keep-alives', the seat's of a
  session no owner serves or of a link whose reading stopped for room) is refused by name.

A get goes to the peers that may answer it (`get-asks-answerers`), as upstream's route does
(`zenoh/src/net/routing/hat/peer/queries.rs` @ `fn compute_query_route(`). Asked of every face, it
would wait for the Final of the peer whose own callback is waiting, until its timeout.

A get's deadline does not wait for the read either. The keep-alive turn beside the read ends
every get whose deadline has passed (`lease_turn`, as upstream's
`.spawn_with_rt(zenoh_runtime::ZRuntime::Net, {`). This holds where the session sends its
keep-alives beside the read.

**Row 19, the all-or-none promise through the egress gate.** Upstream has no all-or-none
publish (`crates/wz-capi-coop/src/engine/push/atomic.rs`: the form is wz's, under the policy
`multi-route-atomic-tx`), so no upstream line counts a face an interceptor refused inside such a
promise. What upstream fixes is how a refusal stands beside the other faces. Each face's egress
interceptors are asked before its transport takes the message, and a face they refuse is not
scheduled, while the route goes on to the next face (`zenoh/src/net/primitives/mux.rs` @
`self.can_schedule(&mut msg) && self.handler.schedule(msg).unwrap_or(false)`, called for each face
from `zenoh/src/net/routing/dispatcher/pubsub.rs` @
`if dst_face.primitives.send_push(msg, reliability) {`). A rule that keeps state counts the message
when it admits it, whether or not the transport then takes it (`zenoh/src/net/routing/interceptor/downsampling.rs` @
`*latest_message_timestamp = timestamp;`). The engine follows both points:

- In phase one, each face's Push is asked of the face's gate first, as a first offer
  (`EgressAsk::Admission`), and only then asked for room.
  - A face the gate admits is asked for room for the Push as the gate leaves it. If the gate
    gives the Push a QoS of its own, the room is asked on that QoS's band, and the Push is later
    sent with that QoS and its express flag.
  - A face the gate refuses takes no part in the promise (`LegRoom::Absent`), as a face that is
    down takes none. It is not short of room, so it neither aborts the publish nor counts as a
    face the publish reached.
  - A refusal the sender is told (`SendWireError::EgressRefused`) ends the publish with it, as
    any refused send does.
- A further pass of a stated retry does not ask the gate whether the Push leaves. The faces it
  refused stay out. The faces it admitted are asked their QoS alone (`EgressAsk::Qos`), as a send
  that offers a message again after the link had no room for it is.
- In phase two, the Push goes under each face's promise as the gate left it, and nothing asks the
  gate again.
- A pass that ends short of room gives every promise back. A rate limit that admitted the Push
  has counted it all the same, as upstream's downsampler counts a message the transport then
  drops.

Debts the rows above found and left unassigned:

| debt | where | what it leaves |
|---|---|---|
| `quic/` on an image | `quic_link` is built without `session-slot` alone (`crates/wz-runtime-coop/src/lib.rs:219`), `quic` takes `alloc` (`crates/wz-runtime-coop/Cargo.toml:308`), and the connections are quinn-proto's over `std` (`crates/wz-capi-coop/src/quic.rs:11`, `crates/wz-link-quic/Cargo.toml:16`) | an image of the slot profile, and an MCU image, carry no `quic/` link; the design that pays it is `docs/design/slot-quic.md` (a connection and its TLS 1.3 handshake of fixed memory, written here) |
| a `ws/` open that is not asked again | paid: `WsLinks::open_initiator` refuses `ws/` as `Unsupported` and begins no connection, as `QuicLinks::open_initiator` refuses `quic/`; the dial's own wait loop is gone, and every `ws/` dial is begun and polled on the session's turns, bounded by its open deadline (`crates/wz-runtime-coop/src/ws_link/links.rs`, `an_open_of_a_ws_link_not_asked_again_is_refused`); the slot profile's `WsStack` dial connects and writes the request alone, and its link reads the answer on the session's turns, writing nothing before it, the session's handshake timing out a server that never answers (`crates/wz-runtime-coop/src/ws_link/slot.rs`, `dial_ws_in`; `WsFraming::client_awaiting`; `a_ws_dial_returns_at_once_and_its_link_reads_the_upgrade_on_its_turns`) | nothing |

Debts of where the TLS and QUIC links read their material, left unassigned:

| what | where it stands | needs |
|---|---|---|
| when `wz-capi-c` reads its TLS and QUIC files | `wz-capi-c` reads every file at the open (`CoopBuild` carries no `tls_at_link`), so a missing root refuses the open where zenoh-c, built on upstream zenoh, reads it at the link and fails only that dial (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @ `let client_config = TlsClientConfig::new(&epconf)`); moving it changes what the library answers, so `tls-material-at-link` states no `zenoh-c` original default | the owner's approval |
| a `tls/` or `quic/` listener whose chain or key does not parse, under mutual TLS with no roots stated | the open names the missing roots ("Missing root certificates while mTLS is enabled."), as `coop_engine/links.rs`'s `listen_half_refused` judges what is stated before any PEM is parsed; upstream parses the chain and the key first and names the PEM (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @ `zerror!("Error processing server key: {err}.")`) | the listener's half parsed in upstream's order before the roots are judged |
| a roots certificate that parses and is no usable anchor | the open says rustls's words of it after "Error processing trust anchor:" (`RootCertStore::add`); upstream says webpki's (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @ `zerror!("Error processing trust anchor: {err}.")`) | the anchor read as upstream reads it in `wz-tls-rustls` |
| a root file that holds no certificate, for a dial | ruled: the zenoh preset follows upstream, whose dial trusts the public authorities alone (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @ `roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),`), and so does the zenoh-c preset, whose TLS link is upstream's; the refusal is the default-off `tls-empty-roots-refused` policy, on in the zenoh-pico preset, whose Mbed TLS makes nothing of such a file (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @ `int ret = mbedtls_x509_crt_parse_file(&ctx->_ca_cert, ca_cert_str);`); a listener under mutual TLS refuses such roots under either value, as upstream's does | nothing |
| a dial's half that does not parse, read at the link | the dial is left unmade and each secure dial is refused with no words of why; upstream's dial fails in its client config's words (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @ `let client_config = TlsClientConfig::new(&epconf)`), which its connect logs | the dial's refusal kept with its words where the connect reports it |

#### The runtime password users are gone

The coordinator ruled on 2026-12-24 that adding and removing a password user while a session runs
goes with the engine and gets no door on the cooperative one. Upstream's `add_user` and `del_user`
are functions inside its transport crate
(`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @ `pub async fn add_user(&mut self, user: User, password: Password) -> ZResult<()> {`,
`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs` @ `pub async fn del_user(&mut self, user: &User) -> ZResult<()> {`),
called by that crate's tests alone, and here too only tests called them. A program that needs it is
the reason to make the door. The cooperative engine holds its table by value, which stays.

T7 took both out of `crates/wz-runtime-tokio/src/extauth_usrpwd_store.rs`, with the lock they
changed the table under and the dictionary loader only a test called; a dictionary is read by
`wz_open_plan::usrpwd_file::read_dictionary`. What is left there, the table one node's sessions
share, went with it once nothing called it, and with it the seam it was read through
(`UsrPwdMethod::responder_with_source` and its `CredentialSource`): a method holds its table.

Two atoms speak of it in their reasons: `access-extauth-usrpwd` names it as what is left to do, and
`session-extauth` says no crate defines the two functions, which is not so today. If the census counts
the deletion as a capability lost, the retirement record names these two; the switch is `auth_usrpwd`
in `deploy/wz-config.toml`.

#### What the buffered advanced subscriber leaves behind

`AdvancedSubscriber::declare_buffered` and `declare_with_options_buffered` go with the engine: the
cooperative engine hands each sample to a callback, and a channel is its host's. One property goes
with them, that a full queue makes the delivery wait. The zenoh-c channel keeps the order and drops
nothing past its depth, by growing
(`a_fifo_preserves_order_and_does_not_drop_on_overflow` in `crates/wz-capi-c/src/handlers.rs`).

### 3.9 T8, the rows it is done by

T8 is done when each row below holds on the build T8 lands. A row names what judges it.

| # | row | judged by | owner | state |
|---|---|---|---|---|
| 1 | the routed differential's four combinations with a wz router, of clients and of peers, give the lines two upstream nodes give through an upstream router | `conformance/differential-coop/tests/routed/mod.rs` (`ROUTERS`, which holds the wz router), run by `zenoh_routed` and `zenoh_routed_peers` | the T8 lane | done: `two_clients_through_a_router_exchange_as_through_an_upstream_router` and `two_peers_through_a_router_exchange_as_through_an_upstream_router` pass with the wz router of `wz-zenoh`'s `engine-coop` build, whose router faces are read on the pool of owners (`crates/wz-capi-coop/src/engine/owners.rs`; `CoopEngine::ownable` keeps back only a face the router gates) |
| 2 | every cell of the router swap is won by the cooperative router (decision 5) | the router swap of `deploy/engine_swap_perf.json`, all its cells from one run of `bx --checks router-engines --source coop=<commit>` (arm U the router node of c2bb188628, the last commit with the tokio engine, arm W that of the commit judged, one machine, the arms alternating; `deploy/router-engines.json`), filled by `scripts/lib/engine_swap_perf_gate.py --fill`; when the exit closes, the set, its actions `router-arm-tokio` and `router-arm-coop`, `deploy/router-engines.json` and the engine form of `scripts/host-bench/ap_matrix.py` are deleted with it | the coordinator's reading; then the T8 lane, a design of its cause for each cell the reading loses | open: five of the ten cells are read, all won, and five are debts, read against upstream's router (Status; section 6, decision 5) |

### 3.10 T4r, the socket keys of an endpoint and of a link kind on the cooperative engine

A capability of T4, the row 21 of 1.2 and the row 22 of 3.8. An endpoint's `#config` part states how the
socket of its link is made, and a document states the same keys once for every link of a kind
(`transport/link/tcp`, `transport/link/tls`). They are keys of the zenoh preset, read by upstream's
own links, and only the tokio runtime acts on them, so the tokio engine cannot leave while a session
that states one opens here alone. This section is the design of the first of them, the two buffers
of a stream socket (built, r1 to r4), and the table of the rest.

**What upstream does (1.10.2).**

- **Five keys are every link's** (`io/zenoh-link-commons/src/lib.rs` @ `pub const BIND_SOCKET: &str = "bind";`
  and the four lines after it): `bind`, `iface`, `so_sndbuf`, `so_rcvbuf`, `dscp`. Three more are the
  QUIC family's (`io/zenoh-link-commons/src/quic/utils.rs` @ `pub const QUIC_INITIAL_MTU: &str = "initial_mtu";`).
- **The two buffers are a stream socket's.** The tcp link reads them from the endpoint's config
  (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `if let Some(size) = config.get(TCP_SO_RCV_BUF) {`),
  each a `u32`, and a value that is none refuses the link. The tls link reads the same two in both of
  its configs (`io/zenoh-links/zenoh-link-tls/src/utils.rs` @
  `if let Some(size) = config.get(TCP_SO_RCV_BUF) {`). No other link names them.
- **They are set on the socket before it connects or binds**, after the device and before the DSCP
  (`io/zenoh-link-commons/src/tcp.rs` @ `fn socket_with_config(&self, addr: &SocketAddr) -> ZResult<TcpSocket> {`),
  by the dial and by the listener alike (`new_link`, `new_listener`). The listener sets its
  listening socket, and neither size on a connection it accepts.
- **A link kind's configuration lies under every endpoint of the kind.** The document's
  `transport/link/tcp/so_rcvbuf` and `so_sndbuf` are rendered into the kind's parameters
  (`io/zenoh-links/zenoh-link-tcp/src/utils.rs` @ `ps.push((TCP_SO_RCV_BUF, &rx_buffer_size));`), the tls
  kind's likewise, and the transport manager lays an endpoint's own parameters over them for every
  listener and every dial, whatever named the endpoint
  (`io/zenoh-transport/src/unicast/manager.rs` @ `// Overwrite config with current endpoint parameters`,
  in `add_listener_unicast` and in `open_transport_unicast_inner`).

**What wz had before T4r.**

- **One parser, in the session core.** `LinkSocketOptions` holds the eight keys as one value
  (`wz-session-core/src/locator.rs` @ `pub struct LinkSocketOptions {`). It is the heap profile's: two of
  its fields are owned strings.
- **The tokio runtime applies them**, by a table of scheme and side
  (`wz-runtime-tokio/src/link_socket.rs` @ `fn of(proto: Proto, side: LinkSide) -> SchemeReader {`), with a
  link kind's layer under an endpoint's own (`LinkDefaults`).
- **The cooperative runtime refuses the part.** A `?metadata` or a `#config` part of an IP endpoint
  is `DialRefused::Unsupported` (`wz-runtime-coop/src/locator_text.rs` @ `fn socket_addr<const IPV6: bool>(`),
  for the reading of an address, of a dial's host and of a listener, and a `quic/` endpoint's
  `#config` the same (`fn quic_carriage(`). The host's stream sockets are given `TCP_NODELAY` and
  nothing else (`wz-runtime-posix/src/stream.rs` @ `pub fn connect(to: SocketAddr) -> Result<Self, PosixNetError> {`),
  so the kernel's own sizes stand. `PosixTcpSocket::hold_receive_buffer` sets one after the connect,
  for tests alone.
- **The document's layer reaches the demo alone.** The reader reads the four buffer keys into
  `ZenohConfig::link_socket_buffers` (`wz-open-plan/src/zenoh_config.rs` @ `pub struct LinkSocketBuffers {`),
  and `key_state` answers `Mapped` for the tcp pair on every engine and for the tls pair in a build
  with the link (`wz-open-plan/src/open_plan.rs` @ `pub fn key_state<E: EngineBuild>(`). The one reader of that field
  is the demo's tokio run (`wz-ap-demo/src/args.rs` @ `let buffers = cfg.link_socket_buffers;`), and its
  effect witness runs through the demo (`docs/config-key-effect-witnesses.tsv`, the four
  `transport/link/*/so_*` rows). `OpenPlan` has no field for the layer. So a
  session the C ABI or the Rust API opens from a document that states one of the four reads the
  key as acted on and sets no buffer. The same holds of the layer's other two
  keys, `transport/link/tls/close_link_on_expiration` and
  `transport/link/unixpipe/file_access_mask`: beside the reader, the demo alone reads the fields
  they are read into. This is a debt
  the reading found, and r3 below pays the buffers' part of it.

**Every key the tokio runtime's `link_socket.rs` takes, and the cooperative engine's answer.** The
tokio columns are that module's table. "Refused" is `DialRefused::Unsupported`, before anything
is opened.

| key | upstream's links that read it | tokio | cooperative today | cooperative after T4r | why a refusal stands |
|---|---|---|---|---|---|
| `so_sndbuf`, `so_rcvbuf` | tcp and tls, dial and listen | applied to the socket under a tcp or a tls link | refused | **applied**, on `tcp/` and `tls/`, dial and listen | none |
| the same two on `udp/`, `ws/`, `quic/` | none | read and dropped (`reads_buffers: false`) | refused | refused | upstream's link of the scheme does not read the key, so upstream opens the link and this engine does not. Stricter than upstream, as it is today for every part; whether such a key is read as inert here is the decision below |
| `iface` | tcp, tls, udp, quic; with `bind` refused on a dial (tcp, tls, udp) and on both sides (quic) | applied (`SO_BINDTODEVICE`); also on `ws/`, a wz extension | refused but on `udp/` | **applied**, dial and listen, by the step after r4; refused on `ws/` | none on the four: a host without the option warns and goes on, as upstream does. Upstream's `ws/` link does not read the key |
| `bind` | tcp, tls, udp, quic, a dial's local address | resolved as each scheme resolves it, bound before the connect | refused | **applied** to a dial by the step after r4; a listener's binds nothing, as upstream's | none: a family that differs from the destination's is refused, as upstream refuses it |
| `dscp` | tcp, tls, udp, quic | written to `IP_TOS` or `IPV6_TCLASS` by the address's family | refused | **applied**, dial and listen, by the step after r4 | none: a host without the option for the family warns and goes on, as upstream does |
| `initial_mtu`, `mtu_discovery_interval_secs`, `segmentation_offload` | the QUIC family | quinn's `TransportConfig` | refused (`quic_carriage`) | **applied**: they stay in the text the host dials or listens on, which reads them into the connection's config (`wz-link-quic/src/tuning.rs` @ `pub struct QuicTuning {`); a value upstream refuses is refused in its words. A connection here hands its socket each datagram apart, so `segmentation_offload` changes no send | none |
| a kind's `so_rcvbuf`, `so_sndbuf` (`transport/link/tcp`, `transport/link/tls`) | the kind's inspector, under every endpoint | `LinkDefaults`, set by the demo alone | read, applied nowhere | **applied** under every `tcp/` and `tls/` endpoint, on both engines' opens | none |
| an endpoint's own TLS keys: `root_ca_certificate_*`, `listen_*`, `connect_*`, `enable_mtls`, `verify_name_on_connect`, `close_link_on_expiration` | tls, quic and quic-datagram, a dial and a listener each its own of them (`io/zenoh-link-commons/src/tls.rs` @ `pub const TLS_ROOT_CA_CERTIFICATE_FILE: &str = "root_ca_certificate_file";`) | applied (`LinkTlsMaterial`) | applied on `tls/` alone | **applied** on each: the open lays them over the session's (`wz-open-plan/src/open_plan.rs` @ `fn link_reads(`), and a dial or a listener of `quic/` is made of its endpoint's (`wz-capi-coop/src/quic.rs` @ `impl QuicMaterial for HostQuic`) | none |
| a kind's `close_link_on_expiration` (tls, quic, quic-datagram) | the kinds' inspectors | `LinkDefaults`, set by the demo alone | read, applied nowhere | unchanged | not a socket key: the secure channel's, a row of its own |
| a kind's `file_mask` (unixpipe) | the kind's inspector | `LinkDefaults`, set by the demo alone | the endpoint's own `#file_mask` is read (`locator_text`); the kind's is applied nowhere | unchanged | not a socket key: the unixpipe link's, a row of its own |

**The design.**

- **One reading of the two keys, with no heap.** `wz_session_core::locator_grammar` gains the reading
  of a config span's two buffers into a `Copy` value of two `Option<u32>`, beside
  `unixpipe_file_mask`, which reads one key of a span the same way. A value upstream's parse
  refuses (empty, not a number, past `u32`) is refused with its key. The heap profile's
  `parse_socket_options` takes its two buffers from it, so the two engines cannot come to read a
  value apart.
- **The config stays the endpoint's, not the locator's.** Upstream's locator is a protocol, an
  address and metadata; the config is the endpoint's alone. So `Locator` gains nothing. A dial
  already carries its endpoint to the stack's stream dial (`DialPeer`,
  `wz-runtime-coop/src/stream_link.rs` @ `pub struct DialPeer<'a> {`), which is where a secure channel
  reads the host it checks. The dial reads the buffers off that text. A listener's open carries
  its endpoint's text to `StreamDial::listen` the same way; today it carries the address alone
  (`wz-runtime-coop/src/ip_stack.rs` @ `LinkProto::Tcp if D::CARRIED => PortListener::Tcp(self.dial.listen(ip.at)?),`).
- **A dial that sizes nothing refuses the key.** `StreamDial::dial_for` and
  `listen_for`, as the trait provides them, refuse an endpoint that states a buffer as
  `LinkOpenError::Unsupported` (`wz-runtime-coop/src/stream_link.rs` @ `pub fn refuse_stated_options(`),
  so no stack opens a link and leaves the key unapplied, and no constant beside `CARRIED` is
  needed: a dial says it sizes a stream by overriding the two. The MCU stacks keep the provided
  answer.
- **The reader takes the part where the build sizes streams.** In a build with the feature below,
  a `tcp/` or `tls/` endpoint whose `#config` holds the two keys alone leaves no part to refuse,
  as a `?metadata` span of `prio` and `rel` leaves none under `session-extqos`
  (`wz-runtime-coop/src/locator_text.rs` @ `fn qos_view(`); the two compose, a text being read when every part of it was.
  A value the grammar refuses is `DialRefused::BadAddress`, the text naming no link, as a bad
  `prio` is. Any other key, and the two keys on another scheme, stay `Unsupported`. All three
  readings take it: an address, a dial's host, a listener.
- **The host's unit dial sizes its socket, and holds its kind's layer.** `PosixTcpDial` and
  `WindowsTcpDial` override the three and set `SO_SNDBUF` and `SO_RCVBUF` before the connect is
  begun or the port is bound (`wz-runtime-posix/src/stream.rs` @ `pub fn connect_sized(`): set
  before a connect, the receive buffer bounds the window the connection offers, and upstream
  relies on an accepted connection starting with its listener's sizes, which r2's test reads back
  on each host it runs on. No second dial type stands beside them: the endpoint travels to the dial
  through `DialPeer` and `listen_for`, and the kind's layer from the document is a
  `StreamBuffers` value the same dial holds, `NONE` where nothing states one, the endpoint's own
  laid over it key by key (`StreamBuffers::over`). A dial no endpoint names (`DialPeer::NONE`) and
  one found by scouting or gossip take the layer alone, as upstream's manager gives it to every
  dial. A `tls/` link is sized by the dial its channel runs over
  (`wz-capi-coop/src/tls.rs` @ `dialer.dial_for(to, peer)`), which holds the tls kind's layer. A
  `setsockopt` the kernel refuses refuses the link, as upstream's `?` does.
- **The plan carries the layer, and says who acts on it.** `OpenPlan::link_socket_buffers` holds
  the reader's `LinkSocketBuffers`, and `EngineCarries::link_socket_buffers` says whether the
  engine sizes a stream (`wz-open-plan/src/open_plan.rs` @ `pub fn engine_acts_on<`). `key_state`
  answers `Mapped` for the four keys only for an engine that carries it, and `Unmapped` otherwise,
  so an open that sets no buffer reports the key among `OpenPlan::ignored`, and the Rust API's
  open refuses a document that states one, as it refuses every unmapped key it is given; an
  engine that does not carry it is handed the reader's default. Each client that opens from a plan
  makes its host dial of the plan's layer where it makes its links today
  (`wz-zenoh/src/api/session/coop_engine/links.rs` @ `pub(super) fn made(plan: &OpenPlan, clock: &host::Clock) -> ZResult<Links> {`,
  and `wz-capi-c`'s `session/coop_engine.rs`).

**The feature boundary.** One feature, `stream-socket-buffers` (the name is fixed with the code,
against the census and the prose-name gates):

- in `wz-runtime-coop`, the reader's acceptance and the listener's endpoint; without it the reader
  is today's, to the byte of its refusal;
- in `wz-runtime-posix`, the unit dials' sizing and the two `setsockopt` calls, each under the same
  `cfg`;
- in `wz-capi-coop`, a forward, and `CoopBuild::CARRIES` reads it;
- turned on by `wz-zenoh`'s `engine-coop` and by `wz-capi-c`'s `os-host`, the two zenoh presets.

`wz-capi-pico` does not name it, so no build of the pico library has it, the preset's or
another's: its host links keep the unit dials (`wz-capi-pico/src/coop_host.rs`), its reader refuses
the part as it does today, and `pico-default` is 0 by construction. zenoh-pico's own tcp link
reads one config key, `tout` (`vendor/zenoh-pico/include/zenoh-pico/link/config/tcp.h` @ `#define TCP_CONFIG_TOUT_STR "tout"`),
and sizes no buffer, so the pico preset owes neither key. A pico build that wants them is one
Kconfig switch over the same seam, added when one asks.

**Steps, each its own commit.**

| step | what | judged by |
|---|---|---|
| r1 | the grammar's reading of the two buffers; `parse_socket_options` reads through it | unit tests of the reading and of each refused value; the tokio locator tests unchanged |
| r2 | the feature in the two runtimes: the reader's acceptance, the listener's endpoint, the provided refusal, the unit dials' sizing on POSIX and on Windows | the reader's table with and without the feature (a key alone, both, with `prio`, a bad value, another key, another scheme, a dial's host, a listener); a dialled and an accepted socket's two sizes read back from the kernel against a socket set directly; a dial that sizes nothing refusing the key |
| r3 | the plan's field, `EngineCarries`, `key_state`; the tokio open's layer through `OpenStance` and `SessionLinks` | the plan's tests per engine build (`a_link_kinds_key_is_acted_on_only_by_an_engine_that_carries_it`); the stance's layer of a document's buffers; a dial's and a listener's config carrying it; the cooperative open refusing the key it does not act on; `config-key-effect-witnesses.tsv` unchanged |
| r4 | the unit dials hold the kind's layer; `wz-zenoh`'s and `wz-capi-c`'s cooperative opens make their dials of the plan; the forwards; `CoopBuild` carries it; row 21 of 1.2 and row 22 of 3.8 close | a session of each opened with an endpoint's keys, with the document's, and with both, its socket's sizes read from the kernel; the endpoint's over the layer; a build without the feature refusing the endpoint; the cooperative open's refusal test turned to its open |

**Left after r4**, each a row of the table above: the demo's cooperative run writing
`--link-config` into its configuration, with the differential's cooperative leg (section 3, the list of what that run refuses);
the QUIC family's three keys; the two kind keys that are no socket's.

**The place of a socket (after r4).** `iface`, `bind` and `dscp` go the way the two buffers went, under a
feature of their own, `link-socket-place`, for `tcp/`, `tls/`, `udp/` and `quic/` at once. What an
endpoint asks of a dial's socket or a listener's is read in one place
(`wz-runtime-coop/src/socket_place.rs` @ `pub struct SocketPlace<'a> {`), whose table holds where
upstream's four links differ: the pair of `iface` and `bind`, the address a name resolves to, and the
end that binds it. A stream socket is placed by the host's dial (`dial_for`, `listen_for`) and a
datagram one where the engine binds it, the mark being the one door a stack's datagram socket gained
(`DatagramSocket::mark_packets`). The `iface` of a `udp/` link stays `udp-interface-bind`'s, and a
`quic/` one is bound by the device whatever that policy says, as upstream binds both. `wz-zenoh`'s
`engine-coop` and `wz-capi-c`'s `os-host` turn the feature on; `wz-capi-pico` and the MCU images do
not name it, zenoh-pico's links reading none of the three but a `udp/` dial's `iface`.

**Decided by the coordinator (2026-12-07).**

1. A key upstream's link of a scheme does not read (a buffer on `udp/`) stays refused, as the
   table keeps it: reading it as inert would widen what opens, and is one line of the reader's
   table if it is ever asked for.
2. r3 gives the tokio engine's open the layer, so the Rust API on the tokio engine does not come
   to refuse a document it opens today while that engine stands.

### 3.11 T9, its rows and which of them wait on T8

T9 is the rest of `wz-runtime-tokio`'s consumers (the T9 row of section 3, 3.7). What it carries
already: `wz-mesh-client` and E7m open on the cooperative engine, `wz-rest` serves a `wz-zenoh`
session, the storage plane is hosted over `StorageHost` (`wz-storage-host`), the switchboard is
attached over the zenoh API's subscribers, and the demo's single-session run and its sessions mode
stand twice, each with the list of what its cooperative form refuses (above, after the step table).
What is left is the rows below. Each lands alone; a row added later takes a name (`doc_rows.py`).

T8 decides one thing T9 reads: whether the router's swap happens (decision 5, 3.9 row 2). So a row
waits on T8 only where it deletes or moves the tokio router, or deletes what the tokio router still
uses. Every other row starts now.

| # | row | waits on | T8 |
|---|---|---|---|
| demo-run-transport | the demo's cooperative single run writes a dialler's `--namespace`, `--compression`, `--qos` and `--lowlatency` into its configuration (`namespace`, `transport/unicast/compression/enabled`, `transport/unicast/qos/enabled`, `transport/unicast/lowlatency`), the QoS extension stated either way, as the tokio run offers it on `--qos` alone; a listener states none of them and answers what its dialler offers, as upstream's does | done: a dialler's namespace, compression, QoS and low latency reach the configuration, QoS stated either way (`coop_demo.rs`, `DialTransport`) | no |
| demo-run-shm | `--shm` on the cooperative run: `transport/shared_memory/enabled`, the demo's `shm` feature reaching the zenoh crate's `shared-memory` | done: `--shm` on either role states `transport/shared_memory/enabled`, stated off without it as the tokio run offers and answers none then (`RoleAsks`); the demo's `session-extshm` turns on the zenoh crate's `shared-memory` (the facade's `zenoh-shared-memory`) | no |
| demo-run-link-material | `--tls-cert`/`--tls-key`, `--tls-ca`, `--tls-connect-cert`/`--tls-connect-key`, `--quic-cert`/`--quic-key`, `--quic-ca` onto `transport/link/tls`, the inverse of the `--config` expansion (`args.rs`, `expand_stock_zenoh_config`), the demo's `tls` and `quic` reaching the zenoh crate's `transport_tls` and `transport_quic` | done: the certificate flags fill `transport/link/tls` as the `--config` expansion reads them, a TLS flag and its QUIC twin naming two files refused (`LinkMaterial`); the demo's `tls` and `quic` turn on the zenoh crate's links | no |
| demo-run-connect | `--connect-retry`, `--connect-timeout` and the transport tuning other than the lease and the batch size onto their `connect/` and `transport/link/` keys | done: `--connect-retry`, `--connect-timeout`, the sequence width, the open bound, the rx sizes and the tx queues reach their keys (`ConnectPhase`, `tuning_members`); the socket keys, the statistics filters and wz's policies stay refused by name, having no key | no |
| demo-run-entities | `--declare-token`, `--liveliness-subscribe`, `--liveliness-get`, `--query-attachment`, `--matching-log`, `--matching-poll`, `--querier-matching-log` declared on the zenoh API; `--declare-id` and `--batch`, which name tokio session doors the API has no counterpart of, stay refused with that reason | done: the token, the liveliness subscribers and get, the matching of the publisher and the queriers and the query's attachment declared on the zenoh API; `--declare-id` and `--batch` stay refused | no |
| demo-run-admin | `--config-queryable` as the document's `adminspace` | done: `--config-queryable` enables `adminspace` under the permits `--no-admin-read` and `--config-write-permit` state, `--metadata` as `metadata` (`admin_members`); on the cooperative engine the listening run hosts it too, so neither `main` nor the `--config` expansion withholds it there (`single_session_admin_refusal`) | no |
| demo-run-observers | `--on-remote-subscriber-log`, `--on-remote-queryable-log`, `--on-remote-liveliness-log` over wz's declaration watch (`wz::ext::declaration_watch`, the zenoh crate's `declaration-watch`): upstream's API tells none of it, a liveliness subscriber naming a token's key alone, a matching listener whether anything matches, the admin space what a node holds when asked (`zenoh/src/net/runtime/adminspace.rs` @ `add_handler!("subscriber", "**", subscribers_data);`) | done: each flag declares a watch of its kind and logs the tokio run's lines with the id the peer declared under, a loss of events in a line of its own (`coop_demo.rs`, `declare_observers`); the watch is the port's (`SessionApi::declare_decl_watch`) on both engines | no |
| demo-run-discovery | `--scout`, alone and with `--reconnect`, stated as the configuration's `scouting/multicast` and `scouting/timeout`, in place of the tokio scouting that finds its locator today (`resolve_scouted_locator`); `--scout-listen` (`scouting/multicast/listen`) | done: `--scout` states no endpoint, scouting on the flags' socket and `scouting/timeout`, and with `--reconnect` the `lookup-after-loss` policy (`coop_demo.rs`, `Lookup`); `--scout-listen` states the socket a client answers on (`scouting_members`) | no |
| demo-run-gateway-south | `--gateway-south` on the cooperative run | done: the flag is the document's `gateway/south`, which the cooperative open places the node's remotes by (`crates/wz-capi-coop/src/open_plan.rs` @ `south: plan.gateway_south,`) | no |
| demo-run-group | `--group-join`, `--aggregation-subscribers`/`--aggregation-publishers`, and the sessions mode's `group_member`, `group_view`, group transport and `access` | done: the group is `wz-zenoh-ext`'s over the session port (`group_join.rs`, the roles `group_member` and `group_view`), the aggregates are the document's `aggregation`, and a group entry of the sessions mode is joined as it states, its `access` over the group with it (`sessions_coop.rs`, `Link::Joins`) | no |
| demo-sessions-schemes | the sessions mode reads the schemes the zenoh crate's links carry (`tls`, `quic`, `unixsock-stream`, `vsock` beside `tcp` and `udp`) off `zenoh::FEATURES` (`sessions.rs`, `coop_schemes`) | done: `coop_schemes` reads every link the zenoh crate carries off `zenoh::FEATURES`, `tls`, `quic`, `ws`, `serial`, `unixpipe`, `unixsock-stream` and `vsock` beside `tcp` and `udp`, and the demo's link keys turn them on | no |
| demo-legs-coop | the demo's E-layer legs of the single-session run and of `--sessions` in a `--coop-engine` form, the condition that deletes each tokio run | the rows above that a leg's flags need | no |
| demo-peer-modes | `--peer` and `--client-node` on the cooperative engine | in part: `--coop-engine` beside either runs one zenoh session of the node's role, listening on every endpoint of its list and dialling every `--connect` one, every flag of the tokio mesh a key of the document it writes (`coop_mesh.rs`, `asked_members`) or a put of its application (`MeshAppAsks`); `--peer-mode linkstate` is refused by the name of its debt; left are the legs, which the tokio mesh still runs | no |
| demo-storage-host | `--storage-host` on the cooperative engine over `wz-storage-host`, the hot reload with it | done: `--coop-engine --storage-host` opens one peer node that hosts its admin space under the flags' permits and starts the storage manager on it as a plugin (`coop_storage_host.rs`); a storage added without a volume is placed on the filesystem volume `--storage-host-dir` roots, or in memory without it (`place_unnamed_storages`); the tokio host's flags this one has no part for (`--storage-gc-*`, `--storage-volume*`, the aggregates) are refused by name with the document key that states the same; Layer E13c runs E13's legs 1 to 4 on it, on a demo built with `engine-coop` and `storage-backend-filesystem`, since the AP-full one turns on `api-compat-rust` and so the tokio engine | no |
| plugin-plane-coop | a node of the cooperative engine acts on its document's `plugins` section: the open keeps it for the session that hosts plugins (`SessionReach::plugin_host`), a plugin the application starts (`Session::start_plugin`) is handed its document and each later write of it, and the storage manager is one (`StorageManagerPlugin`) | done: under `plugin-dynamic-loading` the node loads the plugins its section names from libraries (a plugin's `__path__`, or its name in `plugins_loading/search_dirs` when `plugins_loading/enabled` is on) as it opens and at each later change of the section, 3.7 (b)'s plugins manager (`wz-zenoh`'s `api::loader`); the tokio host's `--plugin`, `--plugins-loading` and `--plugin-search-dirs` are gone with its library plane, and the cooperative storage host takes the two keys in `--cfg` | no |
| integration-storage-rest | `wz-integration-tests`' storage and REST targets on the cooperative engine | done: the REST legs serve a `wz-zenoh` session already (`wz_rest_zenohd_interop`); each storage host leg of Layers E6h, E6i and E6j stands twice, its `coop_engine` form on `--coop-engine --storage-host` with the demo built `engine-coop,zenoh-config`, reading upstream's words where the node's are upstream's (the `memory` volume, the plugin `Started` throughout, the refusal of a write of `adminspace/permissions/read`, which the tokio host takes by its own `admin-read` key, 1.4) | no |
| test-support-split | the test support's engine-free fixtures (`tls-fixtures` and the like) apart from its tokio harness, so a consumer that reads only fixtures names no `wz-runtime-tokio` | done: the fixtures are `wz-host-test-support`'s, which `wz-runtime-tokio-test-support` re-exports, and `zenoh`, `wz-zenoh-ext` and `wz-host-interop-tests`, which read only them, take that crate; those that read the session fixtures or the group as well keep the tokio one until their tests leave the tokio engine | no |
| demo-router-modes | `--router` and `--router-hat` on the cooperative router, beside the tokio ones; the tokio router run goes with the router's swap | T5 to stand twice; the swap (decision 5) to delete | the deletion |
| tool-replay | `wz-replay`'s live half on the zenoh API over the cooperative engine: a peer with a fixed id that dials its destination once, listens on nothing and fails its open when the destination does not answer, its puts blocking on a full queue | done: `live.rs` opens the session from the configuration it writes (`replay_config`), and its live leg's peer is a session of the same API whose subscriber is the witness | no |
| tool-footprint-probe | `wz-footprint-probe`, the binary Layer F measures the facade's codec catalog on, onto the cooperative engine, Layer F's baseline read again in the same commit | the baseline's reading | no |
| tool-e2e-binaries | `wz-e2e-harness` and the `wz-e2e-*` binaries Layer E2 runs, each an acceptor over the tokio session's doors, onto the cooperative engine | done: each binary is a session on the host's cooperative engine (`wz::capi_coop`) driven on one thread by the harness's `run`, which waited on no other row; its handshake, accept, matching and declaration watch planes reach that engine through the facade's own features, and Layer E2 builds each by a command of its own, so a leg runs the subset its binary pins | no |
| facade-runtime-tokio | the facade's `runtime-tokio` and its forwards, once the demo and the tools above name none of them | every demo row, demo-router-modes among them, and the tool rows | yes |
| multicast-tests | the crate that ran a group session of the tokio engine apart from the workspace, and its lane | done: `wz-capi-coop`'s group tests hold what its four tests held, a put as one write (`a_put_on_a_group_session_is_one_write`) and a put and a wire put once each to a subscriber (`a_put_on_a_group_reaches_the_sessions_own_subscriber_and_the_groups_once_each`), and the crate and the lane are gone | no |
| crate-down-to-driver | `wz-runtime-tokio` deleted but the driver of 2.5 | T6's router half and T7, both on the router's swap; every row above | yes |

**The namespace of the two runs differs, and the tokio run's is the defect.** `--namespace` on the
tokio run prefixes what the session sends and nothing else (`crates/wz-ap-demo/src/runner.rs` @
`fn initiator_namespace(role: &Role) -> io::Result<MadeIn> {`). The cooperative run hands it to the zenoh crate's
`namespace`, which also strips it from what the session hears and drops what a node sends
outside it, as upstream's face decorator does (`zenoh/src/net/routing/namespace.rs` @
`pub(crate) struct ENamespace {`). The
cooperative run is the preset's behaviour; a leg whose verdict depends on the difference judges
the tokio run wrong, and demo-legs-coop reads it so.

**The name a dialler verifies differs too, and again the tokio run's is the defect.** The tokio
run checks the certificate of every `tls/` and `quic/` link it dials against the name
`localhost`, whatever host the endpoint names. The cooperative run hands `--tls-ca` or
`--quic-ca` to `transport/link/tls/root_ca_certificate` and keeps upstream's
`verify_name_on_connect`, so it checks the endpoint's own host, as upstream's link does. A TLS
flag and its QUIC twin fill one key of that block, as the `--config` expansion reads them, so two
that name two files are refused.

### 3.12 After T7: what is left of the tokio engine, and the order it goes in

Read on `a56fa1f4c4a`, 2026-12-25. Lines are those of the `.rs` files as they stand, their comments
and tests with them; a test is a function the harness runs. A row deletes a body only when nothing asks for it any
more, so the order is that of the dependents: the demo's runs, the facade, the crate.

**What stands.**

| what | files | lines | tests | who still asks for it |
|---|---:|---:|---:|---|
| `wz-runtime-tokio`, sources | 134 | 160,640 | 1,985 with the row below | `wz`, the test support |
| `wz-runtime-tokio`, `tests/` | 59 | 27,591 | | 286 commands of `scripts/run-ci.sh` name the crate |
| `wz-runtime-tokio-test-support` | 3 | 934 | 5 | the demo and the crate above, for their tests |
| the demo's tokio runs, `crates/wz-ap-demo/src/runner.rs` | 1 | 10,997 | 31 | the demo, whose manifest turns the facade's `runtime-tokio` on in every form |
| `wz-footprint-probe` | 2 | 319 | 0 | Layer F |

**T8 moves no code.** The router is on its pool of owners. What T8 owes is the reading of the five open
cells of 3.9 row 2, and it holds one deletion, `compare-tools` below. Every other row can start without it.

**The rows, in the order they land.** Each lands alone.

| row | what goes | size | waits on |
|---|---|---|---|
| demo-storage-run | `run_storage_host` (907 lines) and, in the runtime, the storage services and `plugins_config.rs` (4,574) | 10 integration files, 42 tests, name `--storage-host` | the flags the cooperative host refuses having a document key a leg can state (demo-storage-host) |
| demo-single-run | `run_demo` (848), `install_session_handles` (649), the sessions mode's tokio half (`sessions_run.rs`, `sessions_driver/port.rs`) | the single run is the one without a mode flag; 5 files, 25 tests, name `--sessions` | demo-legs-coop |
| demo-peer-run | `run_peer_until` (1,913) and, with the row below, the accept loop, the face pump, the peers' board of dials and the forwarder (12,510 in the runtime) | 60 integration files, 193 tests, name `--peer`; its flags are carried | demo-peer-modes |
| demo-router-run | `run_router_hat_until` (1,921) and `--router`; `OTHER_RUN_MODES` empties, and `--coop-engine` has nothing left to choose | 40 files, 184 tests, name `--router-hat`; 11 files, 31 tests, name `--router` | demo-router-modes: a cooperative router run beside it first |
| probe | the probe's calls onto `wz::capi_coop`, Layer F's baseline read again in the same commit | 319 lines, one baseline | nothing |
| facade | `wz/runtime-tokio`, every `wz-runtime-tokio?/` forward of the facade, and the three refusals `deploy/crate_layers.toml` accepts as paid by this exit; `preset-ap-client`, `preset-ap-full`, `preset-ap-router`, `preset-zenoh-cpp` and `domain-runtime` name the cooperative engine | one manifest, one `lib.rs` | the four demo rows, probe |
| runtime-twins | nothing yet: for each test of `wz-runtime-tokio`, the test of the cooperative engine that holds the same promise, or a new one | 1,985 tests when counted, of which 484 in `session/tests.rs`, 161 in `session_glue.rs`; those of `writer_queue.rs`, `storage_manager_service.rs`, `multilink.rs`, `runtime_impl.rs`, `loop_peers.rs`, `startup_phase.rs` and `config/forwarder_tests.rs` are done, one kept in the first and one in the fourth for the unsafe code there until it goes, three in the fifth for a connect list and three in the seventh for the rules changed at run time until the cooperative engine changes them | nothing |
| runtime-crate | `wz-runtime-tokio` and its test support, with the 286 commands and the recorded rows that run them (1,425 in `deploy/test-sets`) | 189,165 lines; 442 files outside name it | facade, runtime-twins |
| compare-tools | the engine pair: `scripts/lib/engine_swap_perf_gate.py`, `deploy/engine_swap_perf.json`, `deploy/router-engines.json`, the set `router-engines` of `bx.toml` and the engine form of `scripts/host-bench/ap_matrix.py` | the tools alone | the router's five cells read (T8, 3.9 row 2); the Rust API's half is gone, its two arms being one build since T7: arm C of `scripts/pico-compare.sh fanin`, `[commands.fanin-engines]` of `bx.toml`, the board `rust-engines` and `--cells-of-run` |

- **Start now, side by side:** runtime-twins, probe, demo-storage-run and the cooperative forms demo-peer-modes
  and demo-router-modes ask for. None waits on T7.
- **The twins are the long part.** The deletions are one commit each; the 1,985 tests are read one by one, and
  a pair is a pair by what it asserts, not by its name.
- **The runtime goes whole.** Its modules are public to the facade, so a module whose last caller is one of
  the demo's runs can go with that run, and what is left goes at runtime-crate.
- `crates/wz-driver-tokio` stays: it is the driver of 2.5 and depends on no crate of this table.

**Five capabilities are wz's own and ran on the tokio engine alone.** Upstream has none of them. The owner's
answer (2026-12-26): the lifecycle queries move to the cooperative engine before the runs that ask for them go;
the other four go with the tokio engine and are built on the cooperative one afterwards, each an entry of the
open-debt register until then.

| capability | where it is asked | what becomes of it |
|---|---|---|
| the lifecycle queries: closing and opening a session of a node by a query, under grants | `--session-lifecycle`, `--node-declaration`; `session-close-ingress` | moves: the router's face answers as a target (`crates/wz-capi-coop/src/engine/router_role.rs` @ `wz_session_core::lifecycle_query::SessionTarget for CoopFace<L, C, Abi>`), and a node of that engine hosts them for its peers (`Session::host_session_lifecycle` of the `zenoh` crate, feature `session-lifecycle`), which the demo's cooperative `--peer` run asks for. A close takes the peer out of what the node holds, so the endpoint that reached it is dialled no more, and a status names that endpoint as a machine of the peer's. A node that routes serves the `open` verb too, both forms, and dials again each peer it was asked to hold (`crates/wz-session-core/src/held_peers.rs` @ `pub struct HeldPeers {`); the demo's router run asks for it with that run (demo-router-modes) |
| the link-state mode of a peer: peers that route for one another over links that do not join them all | `--peer-mode linkstate` | `debt-coop-engine-has-no-linkstate-peer-mode`; the cooperative peer refuses it by that name (`crates/wz-ap-demo/src/coop_mesh.rs` @ `pub(crate) fn refused(&self) -> Vec<String> {`). The routers' own graph (`LinkstateNetwork`) stays: the cooperative router uses it |
| the bound on a router's load: sessions admitted by the CPU share it was told, and closed when its keepalives are late | `--cpu-share`, `--max-data-wait` | `debt-coop-engine-does-not-bound-its-load` |
| the report of a loop that stands in one step | `crates/wz-runtime-tokio/src/liveness.rs` | `debt-coop-engine-reports-no-stalled-loop` |
| a change of the access rules and the downsampling while a router runs | `config-mutate-runtime`, a write under the node's `config/` space | `debt-coop-engine-changes-no-rule-while-it-runs` |

The resource snapshot of a node is not among the four left behind, so it moved (`resource-snapshot`):
the cooperative engine's admin space answers it at `zext/@/<zid>/snapshot`
(`crates/wz-capi-coop/src/admin_space/snapshot.rs` @ `pub(super) struct NodeSnapshot`), under the
space's read permission. A get that finds the period passed takes the snapshot, where a task took it
on the tokio engine.

One went with no run that asked for it, and the answer above does not name it: a change of the users
a node admits by name and password while it runs. The tokio engine kept one table for all of a node's
sessions, and a handshake read it as it stood then (`extauth_usrpwd_store.rs`, deleted); no
configuration key and no command reached it. The cooperative engine holds its table by value from the
open on, so a node there takes a changed table by opening again. Not built yet.

## 4. Interlocks: rows of other lanes that close by deletion

| lane, row | the work left there | closes at |
|---|---|---|
| U1 S1h (`docs/design/one-session-core.md:1628-1725`) | tokio's face pump onto `walk` | T6 and T7: not to be built |
| U1 S3t (`:542`) | tokio's `FacePump` onto the walk | T6 and T7: not to be built |
| U1 T1, residual (`:543`) | the observer engines answer tokens from the entity table | T6 and T7 for the tokio observer; the lwip observer is not this note's |
| U5-2, left (`:465`) | `GroupKeyexprAnswers`, kept for the tokio engine alone | T6 |
| U5-4, left (`:467`) | `wz-host-net`'s `multicast` and `link_interfaces::unicast_addresses_of_multicast_interfaces`, read by the tokio runtime's group sockets (`wz-runtime-tokio/src/lib.rs:3835`, `:3918`) | T9: the module goes with the tokio runtime |
| U5-5, left (`:468`) | the tokio beacon's own `encode_join` | T6, and T9 for `multicast_glue` |
| U4-21 (`:454`) | the Rust door's `periodic_list` in `wz-runtime-tokio/src/advanced_subscriber.rs` | T7 |
| D3 G1 and K7 (`docs/design/one-call-path.md:421`, `:474`), D3-9 (`:496`) | a second engine behind the doors | T2 for pico, T6 for zenoh-c; `SessionApi` then has one instantiation |

The steps the exit waits on:

- **U1 S1:** face rows stepped by one look and walk. T4 and T5 build on it.
- **U1 S2:** a group row. T5 builds on it.
- **U1 P2:** the advanced host bound to the core. T3 and T4 need it for advanced.
- **U1 P1** is closed with no bytes (`one-session-core.md` 5.8) and blocks nothing.
- **D3's receiver (D3-8)** moves pico's doors and zenoh-c's doors together, once both stand on it.
- **U5-4 and U5-6:** the group's end state, which zenoh-c's multicast transport takes at T4.

## 5. Risks

### 5.1 Performance

- **zenoh-c's receive parallelism.** These are the committed readings of
  `docs/parallel-faces-design.md` at four publishers:

  | callback work | tokio per-face drive | reference | one thread for every face |
  |---|---:|---:|---:|
  | none | 12.7 M messages/s | 2.88 M | |
  | 1 microsecond | 3.29 M | 1.35 M | 0.88 M |

  The one-thread reading is `:16`; the others are `:77-78`. The cooperative build must keep the
  1-microsecond cell. With one reader it would fall to one core's figure, so T4's callback pool comes
  before T6.
- **Round trip.** The per-face drive costs 38.0 to 38.6 us against the pool's 34.6 to 35.0 (`:84-95`).
  The note gives most of the difference to the hand-off to a writer task. The cooperative engine
  writes from the caller's thread under the face's send lock, with no writer task
  (`one-session-core.md:189-194`). That is expected to remove the hand-off; it is not measured.
- **The router's fan-out.**
  - The tokio router routes a frame under one table read and writes no face's frames on the routing
    thread (`docs/router-fanout-cost.md` rows 1, 2 and 4).
  - The intermediate (2.4) writes every face's leg from the routing thread, under that face's lock.
    Since the pool of owners (decision 6) the routing thread is each face's owner, so the router's
    reads run on as many threads as the pool is wide; the A5 reading is the first of that form.
  - At many faces it is expected to lose throughput cells against the tokio router's several workers.
  - A5 makes that a reading before the swap, and T8 is the remedy. A router cell
    that is not won is T8's to design (decision 5); `capic-router-node` is on the cooperative engine already. The client and peer
    swap of T6 does not wait for the router.
- **D10.** The 84 cells are already on the cooperative engine. A step moves them only through a body
  of the session core shared with pico: T3's port operations and T4's capabilities behind features.
  Each such step reads the D10 cells of the families it touches.
- **The engine-against-engine table is T0's** (`deploy/engine_swap_perf.json`, read by A5); the
  tables before it were W over zenoh-pico (`deploy/pico_perf_ceiling*.json`).

### 5.2 Windows

- **The host layer waits on a session's I/O completion port** (`crates/wz-runtime-posix/src/windows/posted.rs`,
  `docs/size/win-budget/win-io-structure.md` step W5). Each socket a session's waits hold is associated
  with the port once and keeps one overlapped operation standing: a receive into its link's buffer,
  a listener's `AcceptEx`, or a receive of no bytes behind a read made in the call. The wait is one
  dequeue whatever the count of faces, with no 64-socket set, and the wake is a posted packet, as the
  tokio engine waits through mio on IOCP. A thread's own wait on one socket still polls it
  (`WSAPoll`), and a wait for room on a link that owes its stack the rest of a frame bounds the
  dequeue at a look of a millisecond until W8 posts the send. The faces-scaling cells are to measure
  on pc3-win (`win-io-structure.md` section 6); only pico's cells are measured on Windows today
  (`deploy/pico_perf_ceiling_windows.json`, `deploy/pico_perf_ceiling_windows_x86.json`).
- **zenoh-c's shared-memory arm is built and tested on Windows**, on the cooperative engine, which the
  library's default runs on: the gated `capi` step (`the C ABI crates on this host`) runs the
  library's unit tests with `zenoh-c-shared-memory` beside the default. Its segment is the named file
  mapping `wz-shm-host` makes through `zenoh-shm`.
- **Links with no Windows form.** Unix sockets, vsock and unixpipe have none. Their zenoh-c features
  stay inert there, as the tokio engine's are.
- **Form C over tokio is Unix-only** (2.5). Windows programs get form B.

### 5.3 Which upstream tests are expected to break first (read, not run)

- **zenoh-c, at T3 and T4.**
  - First, the C1cc programs that open a session from a document with a key only the tokio reader
    honours: a namespace, access control, authentication, shared memory, multilink. Each fails at its
    open with a named refusal until its T4 item lands.
  - Then the programs that run several peers or threads, through the per-face contract.
  - wz's own test of two peers whose first callbacks wait for each other
    (`docs/parallel-faces-design.md` section 6) breaks first of all if the driver has one reader, or if
    the two fall in one partition of the pool (decision 4).
- **The Rust API, at T7.**
  - Z8's router-mode tests: 15 of upstream's 31 open router sessions
    (`docs/zenoh-api-on-the-engine.md:51-52`). They break if T5 is not the default.
  - Tests that call `wait()` inside a callback (D4).
  - The shared-memory files.
  - E18 `zenoh_api_session`'s open and close orderings: the scouting delay a router's open waits, and
    the race-free close.
- **pico's Layer Z is not expected to move.** Its default is already on the cooperative engine.

### 5.4 Drift while both engines stand

Two engines keep two copies of each rule, and they disagree: the mutual-dial race
(`docs/c-abi-engine-and-memory.md:31-38`). Until T6 and T7, a difference C1cc or Z8 finds on the
cooperative build is fixed in L3, or recorded as a stated difference (D7 of
`docs/zenoh-api-on-the-engine.md:159-163`). It is never kept as a per-engine switch.

## 6. Decisions of the coordinator (2026-12-05, under the owner's delegation)

The questions this note left open, decided. Each keeps its number, and the sections above are written
to it.

1. **E5 is per library.** A library's tokio path is deleted once that library's own suites pass on the
   cooperative engine. pico's goes at T2, on pico's upstream tests, Layer E and the pico C1cs cases on
   the cooperative engine; it does not wait for zenoh-c's suites. This reads E5 and P5
   (`docs/c-abi-engine-and-memory.md:91-94`, `:295-302`) library by library.
2. **Placement follows the direction of dependence and the consumer.**
   - The router tables, the interceptors, gossip and storage go to `wz-router-core`: `no_std` with
     `alloc`, sans-I/O, over `wz-session-core`'s types. Clients and MCU images never link it. The
     router's admin rows go with them, by the same rule.
   - The configuration document's reader and the open plan go to `wz-open-plan`, the crate the owner's
     plan door (2026-12-03) and the offline tool call.
   - Neither goes into the session core: a client image must not carry a router or a JSON5 reader.
3. **TLS is chosen by target, not by preset.** Host libraries use rustls, through its sans-I/O
   connection (`read_tls`, `write_tls`) driven by the cooperative link layer, with the crypto provider
   upstream zenoh uses at the pinned version. MCU images keep Mbed TLS. So pico's host `transport-link-tls`
   moves to rustls at T2, and zenoh-c's TLS keys and certificate door ride the same provider at T4.
4. **zenoh-c's callbacks run on a bounded pool, not a thread per face.** Each thread owns a partition of
   the faces and runs their callbacks, which is T8's thread-per-core shape. The pool is sized from the
   configuration's runtime thread setting, the core count by default. A face's callbacks stay in order
   on its one thread.
   - Consequence: a blocked callback holds the faces of its own partition, where the tokio engine's
     per-face drive held its own face only (`docs/parallel-faces-design.md:60-72`). The contract test
     (`docs/parallel-faces-design.md` section 6: two peers' first callbacks wait for each other) holds on the cooperative build only when those peers are in two partitions;
     T4 restates the test to the partitioned contract in the commit that builds the pool.
   - D4's blocking wait inside a callback is met when the reply arrives on another link, and ends at
     the get's timeout when only the callback's own link could bring it. It is refused with a named
     error where it would take the last owner or the last shared receive buffer (3.8).
   - Width (2026-12-07): max(the CPUs, 2) where nothing is named, a named width as it is, because
     upstream's receive runtime has two workers on any host, one CPU included; read-team presets only,
     an MCU's and pico's have no pool.
5. **A default moves only when the cooperative engine wins every measured cell** (owner, 2026-12-06,
   in place of "no worse within the tolerance"). A cell is won when the 95% bootstrap interval of the
   cooperative engine's ratio to the tokio engine over the run's alternating boots lies wholly on the
   cooperative side of 1 (A5). A tie or a lead inside the interval is not won, and the preset stays
   on tokio. If the single-engine router does not win every cell, its swap waits for T8. The client
   and peer swap of T6 does not wait for the router.
   - Amended (owner, 2026-12-25): a build that has moved, and whose package reaches the tokio engine
     no more, has no engine to go back to, so holding it for a reading undoes nothing. Such a build
     fails on a cell it loses alone, one whose whole interval is on the tokio engine's side of 1. A
     cell it ties is named, counted as no win and no failure. A cell not measured is a named open
     debt, neither won nor `unread`, and one that names no debt still fails.
   - Amended (owner, 2026-12-26): a package whose default moves in the commit that deletes its tokio
     engine is such a build, asked by its default features and by every feature it has. The Rust API
     is one, in the router's swap and in its own.
   - A build that has not moved keeps the rule as it was: a tied cell and an unmeasured one hold it.
     Today this is the demo.
   - What a debt asks is whether the cooperative router beats upstream's, as the tokio engine is
     going: each names its row of `deploy/ap_superiority.json`, the debt that row is owed to, and
     the physical cores its reading needs. They are fan-out to 16, throughput and CPU per message (5
     cores each), and core scaling at 2 (5), 4 (9) and 8 cores (13), with two threads a core.
     `docs/design/router-on-coop-engine.md`, R11, says where the counts come from.
   - The table, `deploy/router-engines.json` and the two build actions stay until the exit closes
     (3.9, row 2): the table holds the Rust API's four cells as well.
6. **T8's shape is the pool of owners** (2026-12-07). The router's faces are read on the process's
   pool of owners (decision 4), its tables shared by the `routing-table-sharing` policy, which is
   what 2.4 states. A per-core engine with rings (P7) is not built ahead of a reading: the A5
   reading of the router cells decides, and a cell it loses gets a design of its own cause. The
   cells the swap table marked as lost by construction (one engine thread) are read again on the
   pool, and the table says what the reading says.

## 7. What this note does not claim

- The counts of section 1 are `grep` and `wc` at `10b9076680`, and they count comments and
  tests with code: a doc comment that names `tokio::` counts as a line naming
  tokio.
- The size ranges are estimates from one measured pair and two committed notes (3.1). The router's is
  the widest, because the router tables' share of `capic-router-node` has not been read; T0 reads it.
- That the intermediate router reaches the tokio router's throughput. Section 5.1 expects it not to at
  many faces.
- That quinn's and rustls's sans-I/O state machines fit the cooperative link driver's seam without
  change. This lane did not read them.
- That each T4 item is one commit, or that the inventory is complete below the level of a feature or a
  module. A behaviour the tokio engine runs in every build, with no feature of its own, is found by
  C1cc and Z8 on the cooperative build, not by this table.
- That deleting the engine takes tokio out of the graph. The family crates keep it (2.3).
- That the no-heap form of the zenoh-c ABI follows from this note. It is P2's work for that ABI.
