# Lane m-reds: the gate reds of the landing of integration m

The landing of integration m on main (`7dad16d25f`) brought six gate reds, measured on main by
the session that verified it; two more items followed, a test of the TLS provider that asserted a
write the protocol does not promise, and an anchor of the stack-call contracts that names a line
gone from the tree. The branch is `m-reds-1128`, from `7dad16d25f`. Nothing was built or run by
this lane; each step names the commands that verify it.

## 1. The reading

Each red in its gate's own sentence, then its cause.

1. `policy_read_gate.py --check`: `crates/wz-capi-pico/src/session.rs` `dial_role_shape`,
   `listener_shape` and `group_shape` read `SessionPolicy::defaults()`, and the allowed site
   `preset_over` reads it no longer. `f841984b55` moved the read from `preset_over` into each
   shape when every preset session got a region of its shape. A shape carries what the policy
   makes of the arena (`PlanShape::keeps_handed`), so the regions the build lays out when it is
   compiled are laid out under a policy: the one a session whose config states none opens under.
   That is the base `compose_snapshots` composes a config's doors over, which read the build a
   second time.
2. `self_report_lint.py`: `crates/wz-session-mcu/src/group_drive/stage.rs`, in the doc of
   `a_join_ahead_that_cannot_leave_now_is_asked_of_the_step`, asserts `for now` and names no
   tracker. The phrase said "at that moment" of a full socket; it reports no work undone.
3. `script_exercise_census.py --check`: `scripts/host-bench/heap_sites.py` is run by no lane.
   `e72dc8cd20` moved the reader and its selftest to `massif_sites.py`, and `heap_sites.py` kept
   the runs: each arm's router of an `ap_matrix.py` run under valgrind's massif, which needs the
   matrix's programs and a quiet host. `massif_sites.py` did not replace it, and no lane can run
   it.
4. `nondefault_feature_legs_gate.py --check`: `wz-session-mcu` `transport-batching` has no leg
   and no exempt row. The feature builds the group's batch window in the stage (`batch_start`,
   `batch_flush`, `batch_stop`), flushes it ahead of a JOIN and of a Close, and has a test
   (`group_drive::stage::tests::a_batch_window_holds_its_messages_in_one_frame_until_the_flush`);
   no leg built the stage with it.
5. `released_port_gate.py`: `crates/wz-runtime-tokio/src/link_pipeline.rs` `tcp_pair` (shape S)
   and `crates/wz-runtime-tokio/src/udp_pipeline.rs`
   `udp_demux_counts_a_source_it_refuses_once_the_listener_is_gone` (shape D) are unclassified. Neither number is released: the first is dialled while its listener holds
   it, and what leaves the helper is the connected pair, whose accepted end keeps the listener's
   local address; the second test drops the demux handle on purpose, and the UDP socket lives on
   in the pump the accepted face's inputs hold.
6. `layer_direction_gate.py --check`: `crates/wz-capi-pico/src/replay_publisher.rs`
   (`zext_replay_publisher_serve`) and `replay_subscriber.rs` (`zext_replay_subscriber_new`)
   name `crate::keyexpr::pico_safe_key`, a `pub(crate)` helper of the core. `1a7e35bf79` routed the doors through it to read the outbound key gate's switch
   (`OUTBOUND_KEY_GATE`). The doors' own library (`wz-capi-pico-ext`) compiles the same files
   with `crate::keyexpr` its view of the core's C functions, which has no such helper.
7. The non-default tests leg of `wz-capi-coop` (whole crate): `tests/tls_provider.rs`
   `under_mutual_tls_the_listener_takes_a_vouched_client_and_none_else` panicked in `ping`'s
   `write_all` with `Transport(Write(32))` for the client the listener's roots do not vouch for.
   Under TLS 1.3 a client's dial completes before the listener judges the chain the client
   presented, so the listener's close meets the client's ping or its read for the answer, and
   which one is not a fact the protocol fixes. The test asserted the write.
8. The stack-call contracts (`deploy/stack_call_contracts.json`, read by `stack_bound_gate.py`):
   rule `lent-write` anchors `session_actions.rs` `write.write_lent(&mut *slot)`, a line gone
   since `3f987e06e9` moved `send_lent_on` into `transport_tx.rs`.

## 2. The steps

- S1: one read of the build's policies, `opening_policy` in `session.rs`, the policies a session
  opens under before its config states any. `compose_snapshots` starts from it, and the preset
  hands it to every shape (`preset_shapes`, each shape taking the `policy` its creator hands
  it, as `PlanShape::dial_only` already did). The gate's two rows (`compose_snapshots`, the stale
  `preset_over`) give way to one, `opening_policy`: a region and the open of a config that
  states no policy cannot be laid out under two policies.
- S2: the test's doc says "the full socket".
- S3: a DECLARED row of the census: why no lane runs `heap_sites.py` (a quiet host and the
  matrix's programs; every judgement of the read is `massif_sites.py`'s, a Layer C0 leg) and the
  action that runs it (step H0 of `query-heap.md`, section 3.2).
- S4: a hook leg of `wz-session-mcu` with `codec-push,transport-batching,transport-multicast`
  over `group_drive::`: the window's own test, and the group's suite with the window built and
  shut.
- S5: both sites classified `held-elsewhere`, each with the owner its reason names.
- S6: the judgement and its switch are the session core's,
  `keyexpr_canon::outbound_key_gate`: `check_outbound_keyexpr_pico_safe` where the build has the
  gate, every key admitted where it has not. `keyexpr_canon` is a module the extension layer may
  name (`SESSION_CORE_LIBRARY`), so the replay doors call it where they are, and the core's
  `pico_safe_key` maps its refusal to `Z_ERR_INVALID` and decides nothing of its own.
- S7: `ping` reports a refused write as it reports a refused dial (`Unanswered`), so the
  refused client's outcome is "not answered" whichever the listener's close met; the vouched
  halves read their answer through `carried`, which fails naming a refused dial or a refused
  write, so a vouched ping must still land and be answered. Red still if the listener yields a
  connection for the client it refuses, or answers it. The stranger-root test now asserts its
  refusal is the dial's, which it was always read to be.
- S8: `47c536a18d` of `client-transport-1128`, taken by cherry-pick: the anchor is
  `transport_tx.rs` `write.write_lent(slot.frame_mut())`.

## 3. Landed

| Step | Commit | What it did | What its tests hold |
|---|---|---|---|
| S1 | `fb556174af` | `opening_policy`, read once; the shapes and `preset_shapes` take `policy`; `policy_read_gate.py` one row | `preset_region_tests`: every shape has its region under the opening limits and policy, the shapes each their own with the dial role's first; the gate's `--check`: one read, at `opening_policy` |
| S2 | `4205f3749b` | the test's doc without `for now` | `self_report_lint.py` |
| S3 | `ccc453e643` | the DECLARED row of `heap_sites.py` | `script_exercise_census.py --check`: the row is neither stale nor empty |
| S8 | `ca83de95bb` | the anchor of `lent-write` | `stack_bound_gate.py`: the rule's anchor is found |
| S4 | `18c696341f` | the `transport-batching` leg of `wz-session-mcu` | `nondefault_feature_legs_gate.py --check`; the leg: the batch window holds the session's messages in one frame until the flush, and `group_drive::` passes with the window shut |
| S5 | `b5615611ea` | two `held-elsewhere` rows | `released_port_gate.py`: every member classified, no row without a site |
| S6 | `7ddb6f684b` | `keyexpr_canon::outbound_key_gate`; the doors and `pico_safe_key` read it | `keyexpr_canon::tests::the_outbound_key_gate_judges_a_key_by_the_builds_switch`: with the gate, the pico-safe check's answer, `**/a/*` and `home//temp` refused; without it, every key admitted (red if the gate judges a key the switch leaves unjudged, or admits one the check refuses); `layer_direction_gate.py --check`; the pico tests that read the switch (`keyexpr.rs`) unchanged |
| S7 | `cee2c26f34` | `Unanswered`, `carried`; `ping` reports a refused write | the five provider tests that ping; the refused client: no connection yielded and no answer, a refused write or an empty read alike; the vouched clients: their pings land and are answered |

## 4. Size and instructions

No step changes what a release library holds. S1's reads are constant evaluations and
`compose_snapshots` starts from the same value through a `const fn`. S6's `outbound_key_gate` is
`#[inline]`: in the zenoh-pico preset, which has no gate, it folds to the admission
`pico_safe_key` made before, and with the gate it is the same check; the doors' copies are the
extension layer's, which the preset's cases do not carry. The zenoh-pico preset cases and the
receive instructions of the pico-compare subprofile are expected unchanged.

## 5. Open

The doors' library built apart (`wz-capi-pico-ext`, `scripts/pico-additional-forms.sh`) links a
session core of its own, which no feature of that crate builds with `outbound-key-canon`. Its
replay doors read the gate off there, whatever the core they run over was built with: a key a
zenoh-pico peer aborts on is refused by the core's declare with the same `Z_ERR_INVALID`, later;
a key not in canon form by the core's view constructor with `Z_EINVAL`, where the doors built
into the core answer `Z_ERR_INVALID`. Whether that crate forwards the switch, as it forwards
`unstable-api` and `query`, and in which of its builds, is a decision this lane leaves here; the
forms script hands it the features of the core's list that it declares.
