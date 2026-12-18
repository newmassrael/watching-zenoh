# in-build: a branch on a policy's value reads it by the build's domain

Structural replacement `in-build`. Owner: driver-links. Its steps: lopen-4 (step 1, its row in
`deploy/size-steps/register/lopen-4.toml`, design links-open.md 5.1), the gate (step 2), ib-3 to ib-5
(section 5).

## 1. The leak

A policy whose domain the build leaves at one value is a constant of the build. A `Bound` of it
holds no byte and its `get` is the build's default, decided by a `const` block while the build is
compiled (`crates/wz-session-core/src/policy_binding.rs`, `Bound::get`), so the code a branch on it
runs for any other value is not linked. That holds only while the value is read through the
`Bound` at the branch. The value travels: it is copied out of the snapshot into a field of a
stack, into a socket's options, into an argument of a function the compiler does not inline. From
there the compiler no longer knows it, and a branch on it links the code of every value, the
values the domain leaves out included. links-open.md 5.1 measured it on the link's own policies.

The client and peer cases build with no `policy-selection` and no `WZ_POLICY_*_ALLOWS_*`, so every
policy's domain there is its default alone (zenoh-pico's behaviour). The api case has
`config-policy`, whose domains are full: there a branch on a carried value is a branch the build
needs, and nothing in this replacement changes the api image.

## 2. The structure

The read sits at the branch, not at the carrier. `PolicyValue::in_build` (policy_binding.rs) is
that read: `self` where the domain holds more than one value, which costs nothing, and the build's
default where it holds one, decided by the same `const` block as `Bound::get`. Every branch on a
policy's value reads the value through one of:

- `.in_build()`;
- a `Bound`'s `.get()`, or a snapshot accessor whose body is one (`SessionPolicy::<name>()`);
- the policy's `DEFAULT`, or a variant itself.

A carrier is not changed to a `Bound`. A field or an argument that only hands the value on selects
nothing, and a rule over carriers would miss the locals and arguments a value also travels in.
What a value selects is selected at a branch, and the branch is where the rule is held.

## 3. The gate

`scripts/lib/policy_fold_gate.py` reads every Rust file under `crates/*/src` but the generated
policy module and test code, with comments and literals blanked (`rust_comments.py`). A branch is:

- a `match` whose arms name a variant;
- `matches!`;
- `if let` / `while let`;
- `==` / `!=` against a variant.

A method of a policy's own type that branches on `self` (`impl SnResolution { .. match self .. }`)
is one too. A variant cast to a number is a constant, not a branch. The branches whose read is
none of the above are the table `deploy/policy_fold_ratchet.json`, counted by
`<file>::<fn>::<policy>`. The table is the tree's exactly: a new branch fails, and so does a row
the tree no longer reaches until the step lowers it. Each step lowers it and none raises it. Its
legs are in Layer C0 (`scripts/run-ci.sh`, beside `size_register_gate`).

A function `fn <name>(&self) -> <policy>` whose body is one expression read so is an accessor of
the tree's own, and a branch on its call is read as the build's. A row whose branch takes a value
the build's domain does not bound is kept, under `kept` with its reason: a program's own option
for one object, or a seam generic over the package whose build caller reads the value first.

What it does not read:

- `.get()` is accepted by its name, so a `Cell` of a policy's value reads as the build's.
- Arithmetic on a value's discriminant (`width as u8`) is not a branch.
- The generated module's own methods (`id`, `position`) are the generator's, not the gate's.

### 3.1 Correction to links-open.md 5.1

Two names that 5.1 listed are other types of the same name, not policy values:

- `Reconnect` in `wz-capi-coop/src/engine.rs` is `wz_session_core::link_life::Reconnect`, the pace
  of a session's dials. The policy `reconnect` is read inside `Reconnect::of` through the snapshot's
  accessor.
- `HandshakeSieve` in `wz-runtime-coop/src/stream_link.rs` is `wz_session_core::handshake_sieve::HandshakeSieve`,
  the sieve's state.

The gate tells a policy's value by its variants, so neither is a row.

## 4. Where the values come from

`in_build` changes what a branch does only where a value the domain leaves out reaches it, and
such a value comes from no `Bound`: `Bound::select` refuses it. Each step therefore reads, for
each row it lowers, where the carried value comes from: a `Bound`, an accessor, or a door. A door
that takes a value from the program (a config key, a C call) and stores it without `select` must
refuse it there, in that step, with a test. It must not be folded silently at the branch. The
step's commit names that reading per row.

## 5. Steps

Rows at the gate's tip (on lopen-4 and origin/main): 90 branches in 83 rows.

- In crates the pico images link (`cargo tree -p wz-capi-pico` in the client and peer cases:
  wz-capi-pico, wz-capi-coop, wz-runtime-coop, wz-runtime-posix, wz-session-core, wz-session-mcu),
  there are 67 rows: capi-pico 7, capi-coop 4, runtime-coop 2, session-core 54.
- The rows of wz-runtime-tokio and wz-capi-core (6 rows, with one of
  wz-runtime-tokio-test-support) leave with the tokio engine's exit and are not stepped.
- The rows of crates outside these images (wz-router-core 3, wz-node-time 2, wz-capi-c 2,
  wz-runtime-zephyr 1, wz-session-lwip 1) are step 6. No case of the size ledger reads them.

| step | rows | lands | bytes |
| --- | --- | --- | --- |
| 1 (lopen-4) | posix `keep_alive`, udp_link `dial_socket` / `listen_socket` | branch links-open-e3-1218 | estimate 130-150 client, peer |
| 2 (gate) | none: the gate and its table | this commit's branch | 0: no Rust |
| ib-3 | links, handshake, group (5.3) | branch ib3-1218 | measured |
| ib-4 | declarations, keys, interests (5.4) | branch ib4-1218 | measured |
| ib-5 | delivery, replies, queries, replay (5.5) | branch ib5-1218 | measured |
| ib-5b | a path's lane answer held to the domain (5.5b) | branch ib6-1218 | measured |
| 6 | crates outside the pico images (5.6) | branch ib7-1218 | none in a case |
| ib-7 | the rules kept for their every-value tests (5.7) | branch ib8-1218 | measured |

The target, per case, is that a build whose domain is one value links no body of any other value.
For client and peer, that is the sum of those bodies. No body was read by bytes before a step,
because each body is the code of a value that a build of another domain needs. Each step's
verdict records its measured delta in its row.

### 5.3 ib-3: links, handshake, group

- `wz-capi-coop/src/host_group.rs::host_loopback`, `scout.rs::takes_options` (MulticastLoopback).
- `wz-runtime-coop/src/faces.rs::keeps_each`, `::tell_crossing` (CrossingLinks).
- `wz-session-core`:
  - `link_admission.rs::by` (LinkTieOrder) and `::takeover_by` (LinkTakeover);
  - `link_step.rs::judge`, `::judge_refused`, `::established_drops_silently` (HandshakeStrayMessage);
  - `locator_grammar.rs::rule` (EndpointPairRule);
  - `multicast_join.rs::judge_join`, `multicast_params.rs::keep_alive`, `::keep_alive_of`,
    `multicast_rx.rs::group_control` (GroupJoinRule);
  - `reassembly_dispatch.rs::of_policy` (FragmentFirstAfterGap, ReassemblyPoolOverflow).

Where each value comes from, and what the step did (branch `ib3-1218`):

| row | value from | read |
| --- | --- | --- |
| `scout.rs::takes_options` | `policy.multicast_loopback()` (scout.rs, open_plan.rs, scouted.rs), `OsDefault` (scout_datagram.rs); look_up.rs and autoconnect.rs hand it on | `.in_build()` at the match |
| `host_group.rs::host_loopback` | the session's through the accessor, and a group's own (`zext_group_options_t`), which the program states beside the policy | kept: no domain bounds a group's own option (`a_groups_own_loopback_is_taken_over_the_sessions`) |
| `faces.rs::keeps_each`, `::tell_crossing` | the session's `Bound`; a link's stated crossing, refused outside the domain when it is stated (`link_settings.rs`, `LinkSettings` judged by `CrossingLinks::DOMAIN`) | `.in_build()`, `.map(PolicyValue::in_build)` |
| `link_admission.rs::by`, `::takeover_by` | `policy.link_tie_order()`, `policy.link_takeover()` (wz-capi-coop engine.rs) | read in the build's callers `Ranks::of` and `takeover`; the two `_by` are kept: generic over the package, a test hands another package `package` |
| `link_step.rs` (3) | `policy.handshake_stray_message()` (drive.rs) | `in_build(policy)`, the const form |
| `locator_grammar.rs::rule` | `EndpointPairRule::DEFAULT` alone | `in_build(self)` |
| `reassembly_dispatch.rs::of_policy` (2) | the snapshot's accessors | `in_build(policy)` |
| the four `GroupJoinRule` rows | `MulticastParams::join_rule`, whose body is the snapshot's accessor | none: the gate reads `join_rule` as an accessor of the tree's own |

`PolicyValue::in_build` gained its const form, `policy_binding::in_build`, for the `const fn` tables
(`judge`, `of_policy`, `rule`), which cannot call a trait's method. The gate gained the tree's own
accessors and the kept rows (section 3). Rows: 67 in `sites`, 3 kept.

### 5.4 ib-4: declarations, keys, interests

- `wz-session-core/src/shared_key_ids.rs`: 15 branches on KeyWireForm in 10 functions.
- `declare_ext_qos.rs` (3) and `lent_control.rs::envelope` (DeclareQosExt).
- `extbound.rs`: 5 branches on PeerAsksPeersEntities, PeerEndsAsksOnPeers and InitialPushInterestId.
- `interest_build.rs`: 2 branches on LivelinessInterestQos and LivelinessInterestKeyexprs.
- `policy.rs::admitted`, `::pushes_to`, `::carries_target`.
- `session_tables/own_key.rs::rule` (EntityKeyDeclaration).
- `session_actions.rs::retraction_name` (RetractionNaming).
- `declaration_sync.rs` (3).

Where each value comes from, and what the step did (branch `ib4-1218`):

| row | value from | read |
| --- | --- | --- |
| `shared_key_ids.rs` (8 functions) | the session's form off the snapshot; a link's own form, held to the domain where it is stated (`form_in_domain` at the door, the document's `zext/key-ids/links`) | `.in_build()`, and `LinkKeys::form`, `LinkKeyForms::session` read so |
| `shared_key_ids.rs::check_open`, `::form_in_domain` | a form a program or a document stated | kept: they judge the stated form, the domain check itself |
| `declare_ext_qos.rs` (3), `lent_control.rs::envelope` | `DeclareForm` off the snapshot | `in_build`, which `written_form` was; the envelope's QoS now agrees with its header |
| `extbound.rs` (5) | `PeerAsks::of` and `initial_push_interest_id()` off the snapshot; `BESIDE_PEER` indexes every pair, the build reads the one it holds | `in_build` |
| `interest_build.rs::carries_qos`, `::wire_kinds` | `InterestForm::of`, and the fixed form zenoh's own builders write (`build_interest_liveliness_subscriber`, `_get`) | kept: no domain bounds the fixed form |
| `policy.rs::admitted`, `::carries_target` | the snapshot's values (`QueryForm::of`; the open's `liveliness_interest_keyexprs()`) | `in_build` |
| `policy.rs::pushes_to` | `initial_push_remote()` in `start_link_replay` | kept: its test reads the rule for every value |
| `own_key.rs::rule` | `entity_key_declaration()` off the snapshot | `in_build(self)` |
| `session_actions.rs::retraction_name` | `retraction_naming()` | read at its build caller; kept, generic over the package |
| `declaration_sync.rs` (3) | the snapshot's `reliable_gap_reconnect()`, `declaration_sync_timeout()` | `in_build` |

A rule read for every value by its own test stays unfolded: a test build narrows some domains to
one value (those the zenoh session rules carry), so a fold inside it turns the test red. Rows: 37 in
`sites`, 9 kept.

### 5.5 ib-5: delivery, replies, queries, replay

- `wz-session-core`:
  - `delivery_lane/copied.rs::admit_with` (2) and `link_settings.rs::states_dispatch_lane`
    (SubscriberOverload);
  - `reply_sink.rs::on_timeout` and `session_tables.rs::hands_held` (HeldRepliesAtDeadline);
  - `reply_stage.rs::with_err_form` (2);
  - `query_mode.rs` (2);
  - `policy.rs::drops`, `::fails_unsent`, `::refuses_unlinked`, `::lost_at`, `::zenoh_name`.
- `wz-capi-coop/src/arena.rs::keeps_handed` (HeldPublishDrop) and
  `engine/filter_scope.rs::under` (WriteFilterScope).
- `wz-capi-pico/src/get.rs::lend_parts` (HeldPayloadPieces), and `replay_publisher.rs` (4) and
  `replay_subscriber.rs` (2) (ReplayReplyShape, ReplayLiveBeforeAnswer).

Where each value comes from, and what the step did (branch `ib5-1218`):

| row | value from | read |
| --- | --- | --- |
| `policy.rs::fails_unsent`, `::refuses_unlinked` | `send_without_link()` off the snapshot (capi-coop engine, capi-core faces) | `in_build(self)` |
| `reply_stage.rs::with_err_form` (ReplyErrKey) | `ErrForm::of` off the snapshot | `in_build(form.key)` |
| `arena.rs::keeps_handed` | `held_publish_drop()`, and each value of the domain for the layouts | `in_build(value)` |
| `filter_scope.rs::under` | `write_filter_scope()` | `in_build(scope)` |
| `copied.rs::admit_with`, `link_settings.rs::states_dispatch_lane` | a path's own `dispatch_overload` (`zext_path_tasks_t`), which no door holds to the domain | kept |
| `replay_publisher.rs` (4), `replay_subscriber.rs` (2) | `zext_session_facts_t`, the core's report of its own build | kept: the domain is the core's |
| `query_mode.rs::byte`, `::mode_of` | the session's numbering, and zenoh's own column (`wire_byte`, `from_wire_byte`) | kept |
| `policy.rs::zenoh_name` | any width a configuration states | kept: it names each value |
| `policy.rs::drops`, `::lost_at`, `reply_sink.rs::on_timeout`, `session_tables.rs::hands_held`, `reply_stage.rs::with_err_form` (ReplyErrQos), `get.rs::lend_parts` | the snapshot's value | kept: a rule its test reads for every value in a test build of one |

What is left in `sites` (15 rows) is in crates the pico images do not link (step 6).

### 5.5b ib-5b: a path's lane answer held to the domain

A path's `dispatch_overload` (`zext_path_tasks_t`) was the one value of `subscriber-overload`
that reached the lane unjudged: a subscriber's own is held to the domain at its door. A path now
refuses an answer the domain leaves out (`PathRefused::OverloadOutsideDomain`, which the pico
path door answers `ZEXT_ERR_POLICY_OFF`, as a link's crossing), and `copied.rs::admit_with` (2)
and `link_settings.rs::states_dispatch_lane` read it by the domain. Their kept rows leave the
table: 24 kept.

### 5.6 Step 6: crates outside the pico images

The eight branches of wz-capi-c (`offload.rs::spawn`, `overload_value`), wz-node-time
(`event_log.rs::full_policy`, `node_clock.rs::over_source_bounded`), wz-router-core
(`held_declared_key`, `tables_cell.rs::new`), wz-runtime-zephyr (`keep_alive`) and
wz-session-lwip (`keeps_alive`) read their value by the domain. The keepalive tests of zephyr and
lwIP read a value the domain leaves out as the build's, as the fold does. No case of the size
ledger links these crates, so the step moves no image.

What is left in `sites` (7 rows) is wz-runtime-tokio's, wz-capi-core's and the tokio test
support's, which leave with the tokio engine. The 24 kept rows are by kind: a refusal or a domain
check itself (2), a fact the core reports (6), a fixed form zenoh's builders write (2), zenoh's
own naming or consolidation column (3), a generic package seam whose build caller folds (3), a
group's own option beside the session's (1), and a rule its tests read for every value (7).

### 5.7 ib-7: the rules kept for their every-value tests

`policy.rs::drops`, `::lost_at`, `::pushes_to`, `reply_sink.rs::on_timeout`,
`session_tables.rs::hands_held`, `reply_stage.rs::with_err_form` (ReplyErrQos) and
`get.rs::lend_parts` read their value by the domain. Their tests read a value the build's domain
leaves out as the build's: each still states the rule of every value, which a build whose domain
holds them all reads whole. No row of this kind is kept.

### 5.8 Completion

The replacement is complete when no row is kept because its tests read every value, and every
other kept row states the reason of its kind: a refusal or domain check itself, a fact the core
reports, a fixed form zenoh's builders write, zenoh's own naming or consolidation column, a
generic package seam whose build caller reads by the domain, or a program's own option beside the
session's. What is left in `sites` leaves with the tokio engine.
