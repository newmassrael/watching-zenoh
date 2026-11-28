# Lane port-bind: a listener binds port 0 and its dialler is told where it bound

The hook's whole-crate leg of `wz-capi-c` (`--features clock-source,event-ring,supervision,
resource-snapshot,identity-make,lifecycle-doors,switch-doors,segment-sender,rx-callback-offload`,
183 tests at once) went red in
`files::interceptors::a_low_pass_filter_drops_a_payload_past_its_limit_on_both_paths`: the
listener's `z_open` answered `Z_ENETWORK` (-4) at "the listener opens with its policy". The same
build passes the file alone (6 of 6). The listener was stated at a number `free_port()` had
handed out a moment before. Tests are deterministic and are not retried, so the cause is read and
the structure that admits it is removed. The branch is `port-bind-1128`, from `2d82d62e56`.

## 1. The reading: what can hold a picked number

1. Not an earlier scenario of the same test. `run` calls `free_port()` once per scenario, and
   the process ledger (`record_in_process`, `wz-runtime-tokio-test-support`) refuses a number
   it handed out before, so no two scenarios of the binary are given one number. A listener of an
   earlier scenario that lingers cannot refuse the bind either: the tcp listener sets
   `SO_REUSEADDR` (`bind_tcp` in `wz-runtime-tokio/src/link_pipeline.rs`), so a `TIME_WAIT`
   left on the address does not hold it, and the pick reads the socket table
   (`port_in_use`) and skips a number that has any socket on it.
2. Not this process otherwise. Every `bind(:0)` of the process (a peer's `tcp/[::]:0`
   listener) and every outgoing connection's source port is drawn from the kernel's autoselect
   range, and the pick draws below it (`pick_range`). Nothing in the process binds a picked
   number but the session it was handed to.
3. Another process, in the window between the pick and the bind. The claim that keeps two
   processes apart is a `flock` on a file of `$TMPDIR/wz-free-port-claims-<uid>`, held for
   the picking process's life: it separates only processes that pick through this crate and
   resolve the same `TMPDIR`. A test run with another `TMPDIR`, another repository's tests on
   the shared build host, a service, or any program that binds a fixed number is outside it, and
   one that binds the number explicitly after the pick and before the listener takes it.
   `free_port`'s own documentation states this residue ("WHAT IS NOT CLOSED"): nothing a
   function returning a `u16` does can close it.
4. Not excluded by reading, and not closed by this lane: `Z_ENETWORK` also answers an open that
   failed before its bind, a socket or a runtime the process could not make at its open-file
   limit with 183 tests running at once among them (`raise_open_file_limit` exists for that
   class). The open names its cause only with `WZ_CAPI_LOG` set (`log_open_failure` in
   `wz-capi-core/src/drive.rs`); the next red of this class is to be read with it set.

So the structural defect is that a number exists before the bind. The textbook form has none: the
listener binds port 0, the system gives it a port that it holds from that moment, and the dialler
is told the locator the listener reports after the bind. Upstream's own tests that open a pair do
this through `SessionInfo::locators`.

## 2. The structure

- The fact "where a listener bound" has one home, `wz-capi-core`: `SharedSession::listen_locators`
  for the registry of faces and `RouterState::listen_locators` for a node, each set from the
  bound socket's address before `z_open` returns (`drive_listen`, `drive_dial` and the node's
  drive). An ABI reads it and does not compute it.
- `wz_capi_c::session::info_locators` reads it for a loaned session: a Rust function of the
  library, not a C door. zenoh-c 1.10.2 has no door for a session's locators (its header lists
  locators only for a hello and a link), and upstream Rust's `SessionInfo::locators` is
  unstable. A C door (`wz_capi_c_info_locators`) would be an exported symbol with the ABI pin
  (`scripts/lib/capi_c_abi_pin.py`), the header and the size budget behind it: a product
  decision, not taken here. The function exports nothing, so the cdylib's dynamic symbol table
  and the zenoh-pico preset's libraries are unchanged; the receive path is not touched.
- `crates/wz-capi-c/tests/it/listening.rs` is the test side: `LOOPBACK_ANY_PORT` is the
  listener's `listen/endpoints`, and `dial_endpoints(&listener)` the dialler's
  `connect/endpoints`, the one tcp locator the listener lists. The module is gated as the files
  that use it are (`all(feature = "interceptors", feature = "peer")`); a file that moves to it
  widens the gate to the union of the users' gates, so no build compiles a helper it does not
  call.

## 3. Landed

| Step | Commit | What it did | What its tests hold |
|---|---|---|---|
| P1 | `1a4f450289` | `info_locators`; the four `interceptors*` files bind `tcp/127.0.0.1:0` and dial the locator their listener lists | `session::locator_tests`: a peer stated at port 0 lists one `tcp/127.0.0.1:<port>` with a port that is not 0, a client told only that locator opens, and the client, which listens on nothing, lists none; a null loan and a gravestone list `None`. The 21 tests of `files::interceptors*` hold what they held, with no number chosen before a bind |
| P2 | this commit | this note | none |

## 4. The other users of `free_port`, and their order

Read by text on `2d82d62e56` (calls counted with the mentions in comments): 115 files besides the
four above, 344 occurrences. A file moves in a step of its own, with its tests, and lands in the
table above. Each falls in one class, decided when its step reads it:

- A, listener first: an in-process listener opened before its dialler. It binds port 0 and the
  dialler reads where it bound (the helper above in `wz-capi-c`; `info_locators` in its unit
  tests).
- B, the zenoh-pico ABI: the same, through an accessor of `wz-capi-pico` over the same
  `wz-capi-core` fact, added by the step that first needs it and exporting nothing.
- C, a test that holds the engine: it reads `listen_locators()` or `info().locators()`
  directly, as the router node's tests already do (`router_node/engine/port_tests.rs`).
- D, a program started as a child (zenohd, a zenoh-pico or zenoh-c program, a `wz-ap-demo`
  binary): the number is in the child's arguments before the child binds. Port 0 needs the child
  to say where it bound, read from its output or its admin space, program by program.
- E, a number whose subject is that nothing holds it yet: a late listener, a refused dial, a
  retry until a bind succeeds. It cannot bind first. A refused dial takes `refusing_port`, which
  holds a bound socket that never listens; a late listener keeps `free_port` and the residue of
  section 1.3, stated where it is used.

The order: the whole-crate leg that went red first, so the rest of `wz-capi-c`'s `it` binary
(A or E), then its unit tests (A), then `wz-capi-pico` (B), the engine-holding tests (C), and the
child programs (D) last, because each needs its program to report its locator.

### 4.1 `wz-capi-c`, integration tests (A or E)

| File | Occurrences |
|---|---|
| `crates/wz-capi-c/tests/it/files/locality_roundtrip.rs` | 9 |
| `crates/wz-capi-c/tests/it/files/put_cost.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/switch_doors.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/gossip_introduces.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/link_kinds_roundtrip.rs` | 3 |
| `crates/wz-capi-c/tests/it/files/local_delivery_thread.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/node_advanced.rs` | 4 |
| `crates/wz-capi-c/tests/it/files/node_group.rs` | 3 |
| `crates/wz-capi-c/tests/it/files/scouting_autoconnect.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/connect_retry_open.rs` | 12 |
| `crates/wz-capi-c/tests/it/files/scouting_open.rs` | 9 |
| `crates/wz-capi-c/tests/it/files/accept_bounds.rs` | 3 |
| `crates/wz-capi-c/tests/it/files/liveliness_get_own_tokens.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/transport_events_roundtrip.rs` | 4 |
| `crates/wz-capi-c/tests/it/files/time_base_open.rs` | 2 |
| `crates/wz-capi-c/tests/it/files/source_info_roundtrip.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/listener_auth.rs` | 11 |
| `crates/wz-capi-c/tests/it/files/session_roles.rs` | 34 |
| `crates/wz-capi-c/tests/it/files/parallel_faces_roundtrip.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/timestamp_roundtrip.rs` | 2 |
| `crates/wz-capi-c/tests/it/files/listen_set.rs` | 15 |
| `crates/wz-capi-c/tests/it/files/group_roundtrip.rs` | 3 |
| `crates/wz-capi-c/tests/it/files/fragmentation_roundtrip.rs` | 5 |
| `crates/wz-capi-c/tests/it/files/peer_put_routing.rs` | 3 |
| `crates/wz-capi-c/tests/it/files/segment_sender_roundtrip.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/node_connectivity.rs` | 2 |

### 4.2 `wz-capi-c`, unit tests (A)

| File | Occurrences |
|---|---|
| `crates/wz-capi-c/src/publisher.rs` | 1 |
| `crates/wz-capi-c/src/switch_doors.rs` | 1 |
| `crates/wz-capi-c/src/session.rs` | 2 |

### 4.3 `wz-capi-pico` (B, or E)

| File | Occurrences |
|---|---|
| `crates/wz-capi-pico/tests/open_heap.rs` | 1 |
| `crates/wz-capi-pico/tests/clock_source_stamps.rs` | 1 |
| `crates/wz-capi-pico/tests/snapshot_admin_space.rs` | 1 |
| `crates/wz-capi-pico/tests/snapshot_doors.rs` | 1 |
| `crates/wz-capi-pico/tests/tls_handshake_drop_event.rs` | 2 |
| `crates/wz-capi-pico/tests/object_pool_doors.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/teardown_drain.rs` | 3 |
| `crates/wz-capi-pico/tests/it/files/segment_sender_doors.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/reply_err_options_roundtrip.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/open_refuses_a_refused_clock.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/matching_listener_release.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/get_roundtrip.rs` | 8 |
| `crates/wz-capi-pico/tests/it/files/replay_cache_doors.rs` | 5 |
| `crates/wz-capi-pico/tests/it/files/local_delivery.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/session_check.rs` | 4 |
| `crates/wz-capi-pico/tests/it/files/key_ids.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/coop_threads_share_a_session.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/advanced_subscriber_faces.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/noncanon_keys_refused.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/ws_link_roundtrip.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/fragmentation_roundtrip.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/client_only_dials_a_listener.rs` | 12 |
| `crates/wz-capi-pico/tests/it/files/blocking_callback_keeps_session.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/tls_coop_roundtrip.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/queryable_roundtrip.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/accept_timeout.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/remote_only_queryable.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/publisher_declared_options_roundtrip.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/liveliness_face_death.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/listener_multipeer.rs` | 6 |
| `crates/wz-capi-pico/tests/it/files/matching_listener_refused.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/get_to_peer_door.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/listen_and_connect.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/remote_only_local_delivery.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/admin_space_roundtrip.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/pubsub_roundtrip.rs` | 6 |
| `crates/wz-capi-pico/tests/it/files/time_base_accept.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/matching_multiface.rs` | 5 |
| `crates/wz-capi-pico/tests/it/files/mutual_dial.rs` | 4 |
| `crates/wz-capi-pico/tests/it/files/closed_session_declarations.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/connectivity_events.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/decl_watch_doors.rs` | 3 |
| `crates/wz-capi-pico/tests/it/files/payload_release.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/batch_size_per_session.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/connect_group_roundtrip.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/open_scouts_for_a_locator.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/open_in_turn.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/session_memory_door.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/coop_tcp_teardown.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/reply_options_roundtrip.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/put_source_info_roundtrip.rs` | 2 |
| `crates/wz-capi-pico/tests/it/files/session_step_door.rs` | 1 |
| `crates/wz-capi-pico/tests/it/files/querier_declared_encoding_roundtrip.rs` | 1 |
| `crates/wz-capi-pico/tests/no_heap_after_open.rs` | 1 |
| `crates/wz-capi-pico/tests/observation_links.rs` | 1 |
| `crates/wz-capi-pico/src/time_base.rs` | 1 |

### 4.4 Tests that hold the engine (C, or E)

| File | Occurrences |
|---|---|
| `crates/wz-runtime-tokio/tests/it/files/static_scout_open.rs` | 3 |
| `crates/wz-zenoh/src/api/scouting.rs` | 2 |
| `crates/wz-capi-core/src/drive.rs` | 2 |
| `crates/wz-capi-core/src/drive/router_node/engine/port_tests.rs` | 3 |
| `crates/wz-capi-coop/src/tests.rs` | 2 |

### 4.5 Child programs (D, or E)

| File | Occurrences |
|---|---|
| `crates/wz-capi-c/tests/it/files/listener_auth_zenohd_interop.rs` | 5 |
| `crates/wz-capi-c/tests/it/files/router_node_zenohd_interop.rs` | 19 |
| `crates/wz-capi-c/tests/it/files/redial_zenohd_interop.rs` | 1 |
| `crates/wz-capi-c/tests/it/files/config_verdict_zenohd_interop.rs` | 2 |
| `crates/wz-capi-c/tests/it/files/router_node_zenoh_ext_group_interop.rs` | 6 |
| `crates/wz-capi-c/tests/it/files/client_only_dials_a_listener.rs` | 1 |
| `crates/wz-integration-tests/tests/it/files/pico_link_qos_on_wz_capi.rs` | 2 |
| `crates/wz-integration-tests/tests/it/files/pico_initial_interest_twice_and_diff.rs` | 1 |
| `crates/wz-integration-tests/tests/it/files/wz_fixed_memory_tls_zenohd_interop.rs` | 2 |
| `crates/wz-integration-tests/tests/it/files/pico_read_task_twice_and_diff.rs` | 1 |
| `crates/wz-integration-tests/tests/it/files/zenoh_c_scouting_twice_and_diff.rs` | 16 |
| `crates/wz-integration-tests/tests/it/files/wz_declared_publisher_zenohd_interop.rs` | 3 |
| `crates/wz-integration-tests/tests/it/files/wz_declared_commander_zenohd_target_matrix.rs` | 1 |
| `crates/wz-integration-tests/tests/it/files/wz_declared_commander_zenohd_interop.rs` | 2 |
| `crates/wz-integration-tests/tests/it/files/wz_declared_node_zenohd_interop.rs` | 1 |
| `crates/wz-ap-demo/tests/it/files/node_clock_bound_binary.rs` | 1 |
| `crates/wz-ap-demo/tests/it/files/sessions_file_binary.rs` | 1 |
| `crates/wz-ap-demo/tests/it/files/peer_start_window_binary.rs` | 5 |
| `crates/wz-ap-demo/tests/it/files/client_connect_phase_binary.rs` | 1 |
| `crates/wz-integration-tests/tests/it/files/pico_dials_a_wz_listener.rs` | 1 |
| `crates/wz-ap-demo/tests/it/files/peer_start_window_binary_from_a_config_file.rs` | 1 |
| `crates/wz-integration-tests/tests/it/files/pico_listen_and_connect_twice_and_diff.rs` | 2 |
| `crates/wz-integration-tests/tests/it/files/pico_connectivity_diff.rs` | 1 |
| `crates/wz-integration-tests/src/lib.rs` | 1 |
| `crates/wz-integration-tests/tests/it/files/wz_declared_querier_zenohd_interop.rs` | 2 |
