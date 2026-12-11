# T6, the zenoh-c library on the cooperative engine: the features, the ABI and the steps

Status: carried out; section 3.6 of `docs/design/tokio-engine-exit.md` says what stands. What
follows is the note as it was written, when the library had both engines: the design note for step T6 of `docs/design/tokio-engine-exit.md` (section 3, row T6; section
2.2). Read at `origin/main` `d732dd87fb`. Nothing was built or run for it: the counts are read off
the manifests (`cargo metadata --no-deps`) and the sources, and every line number below was read off
that tree.

T6 moves `wz-capi-c`, the library a zenoh-c program links, onto the cooperative engine for every
build, and deletes its tokio arm. The condition it is held to: **the library's symbols, their
signatures and what each one does do not change.** A place where what a symbol does cannot stay the
same is listed in section 4, and each such row needs an `approved_by` before the step that changes
it lands.

## 1. The count, again

Section 1.6 of the exit note counted 49 of 50 features reaching the tokio crates. Read again:

- `wz-capi-c` has 53 features besides `default` (`crates/wz-capi-c/Cargo.toml:85`).
- **Activate the tokio crates: 1**, `engine-tokio` (`:151`), and `default` through it (`:96`).
  This agrees with the ratchet's committed row (`deploy/tokio_exit_ratchet.json`, `wz-capi-c`,
  `activate`).
- **Forward to them: 50.** Each names `wz-capi-core?/<feature>` or `wz-runtime-tokio?/<feature>`,
  the weak form, which hands a feature on only where `engine-tokio` turned the crate on. None of
  them pulls a tokio crate into an `os-host` build. The same 50 are the ratchet's `forward` list.
- **Reach neither: 2**, `os-host` (the cooperative engine, `:160`) and `zenoh-c-no-unstable-api`
  (`:584`, the header arm).
- Each of the 50 also names its cooperative body, or names none because its body is engine-neutral
  (section 2). `lib.rs:64-73` refuses a build with no engine or with both.
- The source: `wz_runtime_tokio::` 23 times and `wz_capi_core::` 44 times under `src`, against
  281 and 172 at the exit note's base. 4 and 16 of them are in `session/tokio_engine.rs` (1,002
  lines). `wz_capi_port::` is named 120 times and `wz_capi_coop::` 70.
- The tokio arm, besides `tokio_engine.rs`, is in:
  - the `wz_tokio_node` items, the tokio node behind a session handle, set by `build.rs:19-24` for
    `router-node` on `engine-tokio`: 103 lines name it, in 12 files with `build.rs`;
  - 8 test modules gated `all(test, feature = "engine-tokio")`, and single tests gated
    `engine-tokio` in `advanced.rs`, `limits.rs` and `abi_origin.rs`.

So the manifest says the move is done but for the default. What the manifest cannot say is whether
each body on the cooperative engine does what the tokio one does. Sections 2 to 4 read that.

## 2. Each feature

What each column says:

- **tokio crates**: what the manifest names. `activates`, `forwards` (weak only) or `none`.
- **cooperative body**: where the feature is carried out on `os-host`.
- **state** is one of three:
  - *present*: the body exists and the feature names it;
  - *rename*: the body exists under another name, and the feature does not name it yet;
  - *no body*: the body does not exist; the row names the step that owns it.

The library's documentation and clippy lane already compiles every feature but `engine-tokio` on
`os-host` (`Cargo.toml` `[package.metadata.wz-docs]`, set `host`). So *present* means the body
compiles there. It does not mean a test of this library runs it there: section 5 lists the tests
still on the tokio engine.

| # | feature | default | tokio crates | cooperative body | state |
|---|---|---|---|---|---|
| 1 | `accept-pending-close` | yes | forwards | `wz-capi-coop/accept-pending-close` | present |
| 2 | `advanced` | yes | forwards | `wz-ext-pubsub` over the port (`engine-host`), the engine's `ticker` and `advanced` column; `advanced.rs:878`, `advanced_plane.rs:68` | present |
| 3 | `advanced-periodic-at-declare` | yes | forwards | engine-neutral: `wz-ext-pubsub/periodic-jobs-at-declare`; the `wz-capi-core?/` line is the tokio arm's alone | present |
| 4 | `auth_pubkey` | yes | forwards | `wz-capi-coop/auth-pubkey` (`CoopBuild::CARRIES.auth_pubkey`) | present |
| 5 | `auth_usrpwd` | yes | forwards | `wz-capi-coop/auth-usrpwd` | present |
| 6 | `clock-source` |  | forwards | `wz-node-time/clock-source` and the engine's node clock | present |
| 7 | `config-verdict` | yes | forwards | engine-neutral doors (`config_verdict.rs`), the link schemes the engine reads (`session.rs:70`) | present |
| 8 | `e2e-sender` | yes | forwards | engine-neutral writer (`e2e_sender.rs` names no engine) | present |
| 9 | `engine-tokio` | yes | activates | the tokio engine itself | retires (C7) |
| 10 | `event-ring` |  | forwards | `wz-capi-coop/event-ring` | present |
| 11 | `gossip` | yes | forwards | `wz-capi-coop/gossip` over `wz-router-core/gossip` | present |
| 12 | `group` | yes | forwards | `wz-ext-pubsub`'s `HostedGroup` over the port (`group.rs:947`, `:1097`) | present |
| 13 | `identity-make` |  | forwards | `wz-capi-coop/tls-rustls`, the files through `wz-runtime-posix` | present |
| 14 | `interceptors` | yes | forwards | `wz-capi-coop/interceptors` and `access-*` | present, but see `switch-doors` |
| 15 | `interest-answer` | yes | forwards | `wz-capi-coop/interest-answer` | present |
| 16 | `interest-future` | yes | forwards | `wz-capi-coop/interest-future` | present |
| 17 | `lease-expiry-close` |  | forwards | `wz-capi-coop/lease-expiry-close` | present |
| 18 | `lifecycle-doors` |  | forwards | engine-neutral (`lifecycle.rs`: no allocation, no session) | present |
| 19 | `link-udp` | yes | forwards | the host's datagram links (`wz-runtime-posix`), gated in `session/coop_engine.rs` by this feature | present |
| 20 | `listen-in-background` | yes | forwards | `wz-capi-coop/listen-in-background` | present |
| 21 | `liveliness` | yes | forwards | `wz-capi-coop/liveliness`, `liveliness-to-self` | present |
| 22 | `liveliness-get` | yes | forwards | `wz-capi-coop/liveliness-get` | present |
| 23 | `local-queryable` | yes | forwards | `wz-capi-coop/local-queryable` | present |
| 24 | `local-subscriber` | yes | forwards | `wz-capi-coop/local-subscriber` | present |
| 25 | `multicast-transport` | yes | forwards | `wz-capi-coop/group-host`, `multicast-beside-unicast` | present |
| 26 | `os-host` |  | none | the cooperative engine (`wz-capi-coop`, `wz-runtime-posix`) | the engine |
| 27 | `peer` | yes | forwards | `wz-capi-coop/listen`, `udp-listen`, `scout-answer`, `scout-autoconnect` | present |
| 28 | `query` | yes | forwards | `wz-capi-coop/query` | present |
| 29 | `queryable` | yes | forwards | `wz-capi-coop/queryable`, `admin-space` | present |
| 30 | `resource-snapshot` |  | forwards | `wz-capi-coop/resource-snapshot` | present |
| 31 | `router-node` | yes | forwards | `wz-capi-coop/router` (T5, R8d): the session routes between its faces | present; meaning change M1 |
| 32 | `rx-callback-offload` |  | forwards | engine-neutral (`offload.rs`), the session limits the plan reads (`session/coop_engine.rs:1253`) | present |
| 33 | `scout` | yes | forwards | `wz-capi-coop/scout-survey`, the window of `scout.rs:136` | present |
| 34 | `scout-wildcard-ask` | yes | forwards | the policy read through the port's ask (`wz-capi-port/src/scout_ask.rs:79`) | present |
| 35 | `segment-sender` |  | forwards | engine-neutral writer (`segment_sender.rs`) | present |
| 36 | `shared-key-ids` |  | forwards | `wz-capi-coop/shared-key-ids` | present |
| 37 | `stats` |  | forwards | `wz-capi-coop/transport-stats` | present |
| 38 | `supervision` |  | forwards | engine-neutral (`wz-node-time/supervision`, `supervision.rs`) | present |
| 39 | `switch-doors` |  | forwards | `wz-capi-coop/link-sets`, `admission-retry`, `publish-target`, `get-to-peer`; the all-or-none form is `wz-capi-coop/atomic-tx`, which this feature does not name | rename (C2a); carried beside `interceptors` (C2b) |
| 40 | `time-base` |  | forwards | `wz-capi-coop/time-base` | present |
| 41 | `timestamping` | yes | forwards | `wz-capi-coop/timestamping`, `stamp-received` | present |
| 42 | `transport_compression` | yes | forwards | `wz-capi-coop/transport-compression`, a link's batches and a group's alike (`CoopBuild::CARRIES.multicast_compression`, C3) | present |
| 43 | `transport_multilink` | yes | forwards | `wz-capi-coop/transport-multilink` | present |
| 44 | `transport_quic` | yes | forwards | `wz-capi-coop/quic` | present |
| 45 | `transport_quic_datagram` | yes | forwards | `wz-capi-coop/quic-datagram` | present |
| 46 | `transport_serial` |  | forwards | `wz-capi-coop/serial-host`: the host's ttys on Linux, Android and macOS and its COM ports on Windows (`wz_capi_coop::host_serial`); a host with no line opener is refused by name (`lib.rs:79`) | present (C4) |
| 47 | `transport_tls` | yes | forwards | `wz-capi-coop/tls-rustls` | present |
| 48 | `transport_unixpipe` |  | forwards | `wz-capi-coop/unixpipe-host`: the host's named FIFOs on Linux, Android and macOS (`wz_capi_coop::host_unixpipe`); another Unix host is refused by name (`lib.rs:98`), and Windows, which has none, leaves the feature inert as upstream does | present (C4) |
| 49 | `transport_unixsock-stream` | yes | forwards | `wz-runtime-posix/unixsock-stream` | present |
| 50 | `transport_vsock` |  | forwards | `wz-runtime-posix/vsock`, Linux (both engines) | present |
| 51 | `transport_ws` | yes | forwards | `wz-runtime-posix/ws` | present |
| 52 | `zenoh-c-no-unstable-api` |  | none | the header arm; names no engine | neutral |
| 53 | `zenoh-c-shared-memory` |  | forwards | `wz-capi-coop/transport-shm`, the buffers of `wz-shm-host` | present |

49 present, 1 rename (one form of `switch-doors`, whose all-or-none form beside `interceptors` has
no body), 1 retiring, 1 the engine and 1 neutral.

What no feature names:

- **The five extension doors on `engine-tokio` alone.** `wz_capi_c_layout_name`
  (`src/abi.rs:1525`), `wz_capi_c_layout` (`:1700`), `wz_capi_c_config_honoured_count` (`:1782`),
  `wz_capi_c_config_honoured` (`:1811`) and `wz_capi_c_config_disposition` (`:1902`) are pinned
  by `scripts/lib/capi_c_abi_pin.py:255-263`. An `os-host` library exports none of them. Their
  bodies exist for the cooperative engine under other names, so the row is *rename* (C1):
  - the layout table lists the ABI's own types and no engine type;
  - the configuration keys come from `wz_open_plan::zenoh_config::honoured_config_keys_in_build`,
    which `os-host` reaches through `wz-capi-coop/open-plan`, since `wz-open-plan`'s
    `open-plan` turns on `zenoh-config`;
  - the session's answer comes from `wz_open_plan::open_plan::session_key_state::<E>`
    (`wz-open-plan/src/open_plan.rs:297`), with `E = wz_capi_coop::open_plan::CoopBuild` in place of
    `TokioEngine` (`src/abi.rs:1947-1957`) and the session reach the cooperative session states in
    place of `tokio_engine::SESSION_REACH` (`session/tokio_engine.rs:401`).
- **`zc_stop_z_runtime`** (`src/log.rs:295`) stops the tokio engine's pool and does nothing on
  `os-host`. The cooperative engine has no pool: a session's read task ends with its close, which
  upstream's contract has the program make before this call. What the symbol does stays the same.

## 3. The symbols and their signatures

- Every exported function is one definition. 847 `#[no_mangle]` functions, no name defined twice
  under two engines' `cfg`s. So a symbol's signature is the same on either engine by construction,
  and the two libraries differ only in which symbols they export.
- Today the difference is the five doors of section 2, read from the source: no other
  `#[no_mangle]` item sits under an engine's `cfg`, and no module that holds one is gated by an
  engine.
- **The gate (C0).** The rule above is a reading of the source. What must hold is a reading of the
  artifacts. Each size case of the zenoh-c ABI on the tokio engine has its cooperative twin marked
  `beside` it (exit note section 3.6). For each pair, compare the defined dynamic symbols of the two
  cdylibs (`nm -D --defined-only`), with every name the tokio library exports and the cooperative
  one does not counted as a delta. The delta is held in a committed table that only falls. Its first
  row is the five doors, and C1 takes it to empty.
- **The layout gate needs C1 first.** `scripts/lib/capi_c_opaque_arms.py` checks a cdylib's opaque
  sizes against upstream's generator by calling `wz_capi_c_layout_name` and `wz_capi_c_layout`
  in the library itself. Until C1, no `os-host` library can be put to it. So the cooperative arm's
  footprints, the part of the ABI a C caller allocates itself, are held to upstream's table by no
  gate.

## 4. Where what a symbol does changes

The rows below are the places where an `os-host` library cannot do what the tokio one does with the
same symbol and the same arguments. A row closed by a body (section 5) is not here: it is carried,
not changed.

| # | symbol | tokio engine | cooperative engine | why it cannot stay | needs |
|---|---|---|---|---|---|
| M1 | the switch doors with a statement (`wz_capi_c_put_ext`, `wz_capi_c_get_ext` and their kin, `src/switch_doors.rs`) on a session opened as a router (`router-node`) | `Z_EUNAVAILABLE`, nothing sent: the tokio node writes to its faces by its own tables and reads no statement (`switch_doors.rs:39-44`) | carried as on any session, because the session itself routes between its faces (`build.rs:16-18`) | there is no node apart from the session on this engine, so no call can tell one from the other; refusing would refuse a statement the session carries | `approved_by` |
| M2 | `wz_capi_c_config_disposition` and `wz_capi_c_config_honoured` (after C1) | the keys `TokioEngine::CARRIES` honours (`wz-capi-core/src/open_plan.rs:33`) | the keys `CoopBuild::CARRIES` honours (`wz-capi-coop/src/open_plan.rs:36`) | the doors report what the library's own build does, so their answers follow the engine. Each key whose answer differs between the two arms is a behaviour of the open that changed. C1 lists the differing keys by comparing the two libraries' answers, and each one not closed by a body row needs approval | `approved_by` for each differing key not closed by C2 to C4 |

What does **not** change, though the engine does:

- **The threads callbacks run on.** zenoh-c runs them on its runtime's two receive tasks.
  `os-host` runs them on the read team (`wz-capi-coop/read-team`, `Cargo.toml` `os-host`), two
  threads. A callback that blocks keeps the session's peers hearing it, because keep-alives go
  beside the read (`lease-beside-read`). `session/coop_engine/tests/blocked_callback.rs` holds this.
- **`zc_stop_z_runtime`**: section 2.
- **The largest message a session sends**: `SIZE_MAX` on both (`src/limits.rs:12-18`).

## 5. The steps

Each step lands alone, and none moves the default before C6.

| step | moves | closes | graded by | waits on |
|---|---|---|---|---|
| **C0** | the symbol gate of section 3: a `scripts/lib` module with `--selftest` and `--check`, reading each `beside` pair's cdylibs, and the committed delta table | nothing; it makes the delta a reading | its selftest; its first table is the five doors | the size lane's `beside` builds |
| **C1** | the five extension doors on `os-host`: the layout table ungated; the configuration doors reading `session_key_state::<CoopBuild>` and the cooperative session's reach | the five doors; the delta to empty | `capi_c_abi_pin.py` on both arms; `capi_c_opaque_arms.py` on the `os-host` cdylib; the doors' tests (`config_disposition_tests`, `layout_tests`, `abi_origin`'s `every_layout_name_has_an_origin`) on `os-host` | C0 |
| **C2a** | `switch-doors` names `wz-capi-coop?/atomic-tx` | the all-or-none form on a build without `interceptors` | `the_switch_doors_statements_are_carried_where_their_policies_are_on` (`session/coop_engine.rs:7792`), its all-or-none leg turned from refused to carried | nothing |
| **C2b** | the all-or-none form beside an egress gate. `wz-capi-coop` carries it out on a build that listens whether or not its links have a gate (`build.rs`: `wz_atomic_tx` is `atomic-tx` with `listen`): each face's link's gate (`interceptors`) is asked of its Push before its room, once a publish however many passes offer it (`engine/atomic.rs`, `Verdicts`), the room is promised for the message as the gate leaves it and on the band it names (`SessionLinkActions::egress_judged_for_room`), and a face the gate refuses takes no part; zenoh-c's default has `interceptors` | the form in the default build | `the_switch_doors_statements_are_carried_where_their_policies_are_on` on `os-host,switch-doors,peer,interceptors`; `wz-capi-coop`'s `tests::atomic_tx::through_the_gate::` (a refused face, a size limit, the QoS overwrite); `wz-session-core`'s `egress_gate` tests of a Push judged for its room | nothing |
| **C2c** | the all-or-none form and a publish's retry on a build that joins a peer's second link to its face. `wz-capi-coop` carries both out on a build that listens (`build.rs`: `wz_atomic_tx` is `atomic-tx` with `listen`; `CARRIES_ADMISSION_RETRY` in `lib.rs`), under the hold each face's sends are made under: the face's own send place where the face's locks are made (`CoopEngine::atomic_on_faces`, `CoopEngine::retry_on_faces`), a build with `transport-multilink` that listens and is not a router among them (`docs/design/coop-multilink-face-locks.md`), and the session's one lock where the locks are withheld (`WZ_COOP_VALUE_LOCKS=off`; `CoopEngine::atomic_on_links`, `CoopEngine::retry_on_links`). zenoh-c's default has `transport_multilink`, which no longer turns either form away | both forms in the default build | `the_switch_doors_statements_are_carried_where_their_policies_are_on` on `os-host,switch-doors,peer,transport_multilink`, whose asserted branch (`CARRIES_ATOMIC_TX`, `CARRIES_ADMISSION_RETRY` held to the form) turns from refused to carried; `wz-capi-coop`'s `a_face_two_links_carry_takes_a_stated_publish_in_the_form_of_its_locks` in both forms of the locks | nothing |
| **C3** | multicast compression on the cooperative engine. Done: `CoopBuild::CARRIES.multicast_compression` is the build's `transport-compression`, so a document that enables it on a group joins the group with its batches behind the session core's wrap, which the group's send place and read already ran, a build without it refuses the key, and one whose sends are lent only refuses the group as it does a compressing link | the multicast half of `transport_compression` | `a_put_crosses_a_compressing_group_compressed` and `a_member_of_a_compressing_group_hears_another_leave_before_its_lease` (`wz-capi-coop`, `tests::group`), with `a_lend_only_build_refuses_a_member_of_a_compressing_group`; `a_compressing_group_is_carried_or_refused_by_the_build` (`open_plan`); `a_compressing_groups_batches_cross_between_this_engine_and_the_link_form` and `wz-runtime-tokio`'s `a_compressing_groups_put_is_the_batch_the_kept_walk_reads`, each engine's batches read by the session core's walk of the other form; `two_peers_on_one_compressing_group_carry_a_put` (`wz-capi-c`, Layer M) | nothing |
| **C4** | `serial/` and `unixpipe/` on every host `wz-runtime-posix` opens them on. Done: `serial/` is the host's ttys on Linux, Android and macOS and its COM ports on Windows, `unixpipe/` its named FIFOs on Linux, Android and macOS; a host with no opener is refused by name (`lib.rs:79`, `lib.rs:98`), and on Windows, which has no named FIFO, `transport_unixpipe` is inert as upstream's is. Neither feature is in the default | the two links off Linux and Android | `a_serial_listener_opens_on_a_tty_and_refuses_what_is_none` and `a_client_reaches_a_peer_over_unixpipe` on Linux and macOS, `a_serial_listener_on_a_port_the_host_has_not_is_refused_as_a_line` on Windows (`session/coop_engine.rs`); the two hosts off Linux are read by the observed step of `.github/workflows/platform.yml` | nothing |
| **C5** | done, but for what only the tokio engine has: the modules and the tests that were gated `engine-tokio` run on either engine (`abi.rs`'s two unit-test modules among them), the integration files open their sessions on the engine the build has, and the test build names neither tokio crate: the port and TLS fixtures are `wz-host-test-support`'s, the scouting stand-in answers over the host's sockets with the core's decision (`tests/it/scout_stand_in.rs`), and the auth doors are judged against zenohd. What stays gated is the tokio arm's own: `bytes.rs`'s `received_slices_tests` (`rx-shared-bytes`, which only that engine's runtime turns on) and `outbound_chunk_tests` (its shared session), and `limits.rs`'s `the_tokio_engines_bound_is_its_routers_which_is_none` | the tests' tokio dev edge: `wz-capi-c`'s row of `dependents` under `wz-runtime-tokio` is `normal` alone (`deploy/tokio_exit_ratchet.json`) | each test by name on `os-host` | nothing; the three that stay leave with C7 |
| **C6** | `default` names `os-host` in place of `engine-tokio` | the default on the tokio engine | C1cc whole on the default; every `wz-capi-c` test; the zenoh-c performance cells (decision 5, `engine_swap_perf_gate.py`); the size cases | C0 to C5; M1 and M2 approved; the router's swap (exit note T5) for `capic-router-node` and `capic-default` |
| **C7** | the tokio arm out: `engine-tokio`, `session/tokio_engine.rs`, the `wz_tokio_node` items and `build.rs`'s cfg, the 50 weak forwards, the `wz-capi-core` and `wz-runtime-tokio` dependencies (`Cargo.toml:716`, `:795`) | `wz-capi-c`'s rows of the ratchet, to empty | the ratchet (`tokio_exit_ratchet.py --check`); C1cc; the symbol gate, with no tokio library left to compare, retires with the pair | C6 |

C2a and C3 change no symbol. Each makes a symbol carry on `os-host` what it carries on the tokio
engine, so each is a body row, not a section 4 row.

## 6. What this note does not claim

- That a *present* body passes this library's tests on `os-host`. C5 is where that is read.
- That the 847 symbols are all of zenoh-c's ABI. They are what this library exports. Its coverage of
  upstream's header is the C1cc lane's reading.
- Any size or performance figure. The exit note's section 3.1 and the `beside` cases hold those.
