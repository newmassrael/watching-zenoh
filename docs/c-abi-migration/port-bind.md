# Test listeners bound to port 0

Status: in progress, 2026-12-22.

How a test's listener binds port 0 and its dialler is told where it bound, so that no port number
exists before the bind (P1 landed for the `interceptors` files of `wz-capi-c`; section 4 is the
open order for the other users of `free_port`). The fact of where a listener bound is
`wz-capi-core`'s (section 2).

The reason: the hook's whole-crate leg of `wz-capi-c` (`--features
clock-source,event-ring,supervision,resource-snapshot,identity-make,lifecycle-doors,switch-doors,segment-sender,rx-callback-offload`,
183 tests at once) went red in
`files::interceptors::a_low_pass_filter_drops_a_payload_past_its_limit_on_both_paths`: the
listener's `z_open` answered `Z_ENETWORK` (-4) at "the listener opens with its policy". The same
build passes the file alone (6 of 6). The listener was stated at a number `free_port()` had
handed out a moment before. Tests are deterministic and are not retried, so the cause is read and
the structure that admits it is removed.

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
  (`scripts/lib/capi_c_abi_pin.py`), the header and the size budget behind it: a decision
  about the exported surface, not taken here. The function exports nothing, so the cdylib's dynamic symbol table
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

## 4. The other users of `free_port`, and their order

A file moves in a step of its own, with its tests, and lands in the table above. Each falls in one class, decided when its step reads it:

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

The files of each class are read from the tree when the step that moves them starts
(`rg -c 'free_port\(' crates`), not kept here: `wz-capi-c`'s `tests/it/files` (A or E) and its
unit tests (A); `wz-capi-pico`'s `tests` and `tests/it/files` (B, or E); the tests that hold the
engine in `wz-capi-core`, `wz-capi-coop`, `wz-zenoh` and `wz-runtime-tokio` (C, or E); the
zenohd, zenoh-pico, zenoh-c and `wz-ap-demo` interop files of `wz-capi-c`, `wz-integration-tests`
and `wz-ap-demo` (D, or E).
