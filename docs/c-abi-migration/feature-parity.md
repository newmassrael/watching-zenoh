# Feature parity: what wz does inside a feature the API twin shares with zenoh-pico (feature-parity)

Status: the reading of section 1, the tables of sections 2 to 7, and the steps of section 8; steps
FP-M1a and FP-M1b landed beside this note (section 9); FP-T1 is read (section 9.3) and its off
form is the next step, FP-T1b. The owner's principle of 2026-11-27 is the frame:
every behaviour zenoh-pico does not do is a switch the zenoh-pico preset turns off. D-API-1
(`api-size.md` section 4.1) turned off, in the like-for-like twin `pico-api-coop-nostd`
(`configs/profiles/host-peer.conf`), the behaviours wz has beside zenoh-pico's features; this note
reads the work wz still does INSIDE the features the twin shares with zenoh-pico, feature by
feature, largest excess first: `multicast-transport` +104 KB over zenoh-pico, `advanced` +62 KB,
`query` +55 KB, `peer` +45 KB, `queryable` +31 KB, `multi-thread` +28 KB, `connectivity` +27 KB
(`size_ledger_gate.py --per-feature pico-api-coop-nostd` on the integration branch of 2026-11-28).

Each row is one behaviour: what zenoh-pico 1.10.2 does for it (`vendor/zenoh-pico`, file @
needle), the wz bodies and their bytes in the listing of section 1, and the owner's ruling that keeps
it on in the zenoh-pico preset, if one does. A behaviour zenoh-pico does not do and no ruling keeps
is a step of section 8. A row whose work is zenoh-pico's in a larger body is form, and belongs to the
lane named for it; this note does not repeat those lanes' steps, it names them.

Nothing here was built or measured by this lane: the bytes are read from a listing main's
verification pool kept, and each step's figure is an estimate from it.

## 1. The reading

The listing is the unstripped library of the twin that the capability-cost gate built, the
integration branch's head of 2026-11-28 (`chore(config): Regenerate the outputs of integration m
once more`, one file of the engine's registry from this lane's base):
`crates/target/capability-cost/pico-api-coop-nostd/x86_64-unknown-linux-gnu/capi-nostd/libwz_capi_pico.so`,
`.text` and `.text.run` 694,734 bytes, 684,967 of them disassembled into instructions.

`objdump -d -l --inlines --no-show-raw-insn` gives each instruction its source line and the chain
of frames it was inlined through. Each instruction's bytes are given to the innermost frame of the
chain that lies in a wz source file (`crates/`, the generated `out/`, `vendor/sce`), so a call into
`core` or `alloc` that was inlined counts for the wz line that made it, and summed by file, by line
and by the function that line lies in. A row's bytes are that sum: the bytes the behaviour's own
lines put in the library wherever they were inlined, not the size of one symbol. A body shared by two
behaviours is counted once, under the row its lines belong to.

| family, by file | bytes |
|---|---:|
| the group's link: `wz-runtime-posix` `multicast.rs` 8,535, `group_locator.rs` 2,618, `host_group.rs` 1,696, the transports 440 | 13,289 |
| the host's interface table (shared with the scouting window) | 3,231 |
| the group's receive and members: `multicast_dispatch.rs` 9,813, `multicast_rx.rs` 2,098, `multicast_member_scope.rs` 1,446, the JOIN's decode, judge and machines 2,038, the rest 1,348 | 16,743 |
| the group's face in the engine: `engine/group.rs` 13,773, `group_drive` 5,122, the port's group 535 | 19,430 |
| the group's send and replies: `multicast_tx.rs` 2,704, `multicast_reply_sink.rs` 1,467 | 4,171 |
| the advanced plane: `wz-ext-pubsub` and the doors' `advanced*.rs` (the subscriber 20,518, the cache 11,305, the publisher 4,385) | 49,127 |
| the asking end of a query (the doors, `lent_request`, the engine's gets, the port) | 22,943 |
| the answering end (`lent_response`, the reply stage and hold, the engine's replies) | 14,898 |
| connectivity (the doors' `connectivity.rs` 8,683, the engine's `told.rs` 1,415) | 10,098 |
| the host's locks (`wz-host-sync`) | 16,886 |

## 2. `multicast-transport`

zenoh-pico's multicast transport is the receive and its dispatch
(`src/transport/multicast/rx.c` @ `z_result_t _z_multicast_handle_transport_message(`), the JOIN,
keep-alive and lease tasks (`src/transport/multicast/lease.c` @ `_zp_multicast_lease_task_fn`) and
the two sockets of a group (`src/link/transport/udp/udp_multicast_posix.c` @
`z_result_t _z_listen_udp_multicast(`); `feat-mcast.md` section 2 pairs it with wz's bodies row by
row and its steps F1 to F9 took out the form that had no ruling. The rows below are the behaviours.

| id | behaviour inside the feature | zenoh-pico 1.10.2 | wz body and bytes (section 1) | ruling, status |
|---|---|---|---|---|
| M1 | two sockets a group, joined on the named interface | `src/link/transport/udp/udp_multicast_posix.c` @ `IP_ADD_MEMBERSHIP` | `multicast.rs` 8,535 (`Plan::fill_unspecified` 930, `HostGroupReceive::await_member` 726 and `receive` 628, `LinkPlan::bind_link` 578, `LinkPlan::resolve` 426), `HostGroups::join` 1,387, `UdpGroup::read` 639 | the same work; the larger part is the plan over a generic socket (`feat-mcast.md` 8.5, T-LINK) |
| M2 | a group endpoint's `#ttl=`, `#bind=`, `#dscp=` | `src/link/multicast/udp.c` @ `UDP_CONFIG_IFACE_KEY`: `iface` and `join` alone | 0 in the twin | switched: `multicast-locator-keys` (D1), off in the preset |
| M3 | a datagram walked, its member found by its source, a frame's sequence number judged, a chain reassembled per member | `src/transport/multicast/rx.c` @ `static z_result_t _z_multicast_handle_frame(` and `_z_find_peer_entry` | `multicast_dispatch.rs`: `PeerSlot::init_in` 2,086, `matches_src` 949, `scan_by_src` 800, `free_row` 331, `evict` 407; `multicast_rx.rs` `walk_kept` 924, `reassembling_tail` 291 | the same work in bounded rows, where zenoh-pico keeps a heap list: the C library's no-heap contract (owner; `feat-adv.md` O4) |
| M4 | a JOIN judged, a member admitted or its terms renewed, an incompatible member dropped | `src/transport/multicast/rx.c` @ `static z_result_t _z_multicast_handle_join_inner(` | `ingest_join_qos` 308, `multicast_join.rs` 220, `join_decode.rs` 349, the JOIN codec 405, the member machine 718 | the same work |
| M5 | a JOIN judged by either of two rules (room first, or the terms first) | one rule, the terms first (the same needle as M4) | the room-first branch of `judge_join` (two compares in `multicast_join.rs` 220) | not a switch (`feat-mcast.md` D4): the pico ABI opens every group under the terms-first rule, so the other is a value no pico build gives; under 100 bytes |
| M6 | a member's frames on eight priority conduits (the JOIN's QoS extension) | none: its JOIN states one conduit (`src/transport/multicast/lease.c` @ `next_sn._is_qos = false;`) and its frames are judged on it (`_sn_rx_sns._val._plain`) | 0 in the twin (`multicast_dispatch.rs:784`, `transport-qos`, has no byte) | switched: `transport-qos`, off in the preset |
| M7 | the lease's sweep, the keep-alive and the periodic JOIN | `src/transport/multicast/lease.c` @ `_zp_multicast_lease_task_fn` | `sweep_with` 396, `session_duties` 189, `GroupRun::step` 996, the stage's `write_join` 242 and `join_at_once` 392 | the same work; the JOIN ahead of the stage's first frame is zenoh-pico's JOIN at the open (`src/transport/multicast/transport.c` @ `next_sn._is_qos = false;`) |
| M8 | a Close read as the member's departure | `src/transport/multicast/rx.c` @ `case _Z_MID_T_CLOSE: {` | `retire_member` 726 (with M12) | the same work |
| M9 | a member's arrival and departure told to the connectivity watchers | `src/transport/multicast/rx.c` @ `_z_connectivity_peer_connected(` | `MemberRows`: `take_untold` 495, `holds_untold` 445, `keep_untold_of` 290, `first_untold` 286, `rows_held` 204 | the same events; held untold and told outside the session's lock is the read slot's form (`feat-conn-scout.md` K3, the owner's DEC2 keeps one form) |
| M10 | the session's declarations sent to the group | every declaration is sent on the transport (`src/net/primitives.c` @ `_z_send_declare`) | `announce_to_groups`, `retract_from_groups` (`feat-mcast.md` F6), `GroupDeclare::multicast_tx_declaration` 949 | the same work |
| M11 | a member's Interest in what is declared now answered, a JOIN pushed ahead of the answer | `src/session/interest.c` @ `// Push a join in case it's a new node` and `if (_Z_HAS_FLAG(flags, _Z_INTEREST_FLAG_CURRENT)) {` | `answer_asks` 85, `GroupKeyexprAnswers` 1,467 (`take_declarations` 536, `asked_lent` 334) | the same work |
| M12 | what a departed member declared retracted when it leaves | not done (`src/transport/multicast/rx.c` @ `TODO: cleanup here should also be done on mappings/subs/etc...`); the session's interests are told the connection dropped (`src/transport/multicast/lease.c` @ `_z_interest_peer_disconnected(s, &peer->common);`) | `hand_member_retractions` 769, `multicast_member_scope.rs` 1,446 | **kept by the owner's ruling (`feat-mcast.md` 4.1, D3)**: wz's write filters forget a departed member by its retraction, where zenoh-pico's forget it by the dropped connection |
| M13 | a group send that never blocks the session on a full socket | a blocking send (`src/transport/common/tx.c` @ `_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL)`) | 0 of the hold in the twin | switched: `multicast-send-hold` (D2), off in the preset |
| M14 | a liveliness subscriber's and a write filter's Interests asked of the group, and ended | `src/net/filtering.c` @ `uint8_t flags = interest_flag \| _Z_INTEREST_FLAG_RESTRICTED \| _Z_INTEREST_FLAG_CURRENT;`, `src/net/liveliness.c` @ `uint8_t mode = history ?` | `GroupFace::ask_liveliness` 425, `ask_filter` 285, `end_filter` 186, `ask_keyexprs` 92 | the same work |
| **M15** | a member's Interest in what is declared FROM NOW ON kept, and answered each time the session's declarations change | none: the Interest is answered for what is declared now and not kept (`src/session/interest.c` @ `z_result_t _z_interest_process_interest(`, which has no branch for `_Z_INTEREST_FLAG_FUTURE`); every later declaration reaches the group as M10 sends it | the group's leg of `CoopEngine::settle_faces` (`engine.rs` @ `.settle(HeldFace::new(group.at(), group.id()), group.replies());`), the peer's Interest rows and their reconcile (`pubsub.rs` `InterestSide` 1,180 and `SubscriberPeer`'s Interest half 814, `slot_observer.rs` `drain_declare_replies` 799, `Registry::reconcile_subscribers` and `reconcile_face` 195), shared with M16 | **switched: `interest-future` (FP-M1b, section 9.2)**, off in the preset |
| **M16** | a link's peer's Interest answered, in a build that joins groups | none on unicast (`src/session/interest.c` @ `// Nothing to do on unicast`) | `settle_faces`' links 353 and M15's rows; it is the release behaviour `interest-answer` (`feat-peer.md` W4), which the twin's profile leaves off, turned on again in the twin by `wz-capi-coop`'s `group = ["interest-answer", ...]` and `wz-session-core`'s `session-multicast = [..., "interest-answer"]` | **no ruling, and against D-API-1: step FP-M1a** (section 8) |

What is left of the feature's excess beside M15 and M16 is form, each with its lane:
`Core::join_group` (F5's rest, then `docs/size/steps/peer-rows.md` R5), the second transmit pipeline
(`feat-mcast.md` F7, the group-link-writer lane), the stage's cells (F8b), and the group's rows in
the face table (R5).

## 3. `advanced`

`feat-adv.md` section 6 rules each behaviour; listing: section 1's 49,127.

| id | behaviour | zenoh-pico 1.10.2 | wz bytes | ruling, status |
|---|---|---|---|---|
| A1 | the subscriber's sweep of sources that went quiet | a source kept until the subscriber goes | 0 in the twin | switched: `advanced-source-retention` (O2) |
| A2 | the node clock a publication is stamped from | `z_timestamp_new`, the system clock | 0 in the twin | switched: `advanced-node-clock` (O3) |
| A3 | the `_time` selector's grammar | `strtod`'s grammar, the same | `time_range.rs` 6,723 | not a switch (O1): the same grammar in a larger reader, form (`feat-adv.md` A17, contract C72) |
| A4 | the plane on the session's bounded rows | the heap | the cache ring 11,305 | not a switch (O4): the no-heap contract |
| A5 | one host of the plane for both engines | its own plane | the subscriber host 20,518 | not a switch (O5): the structure, not a behaviour |
| A6 | source info read on receive | the same | behind `pubsub-source-info` | not a switch (O6) |

No behaviour of `advanced` is left without a switch or a ruling; its excess is the form of each
declaration (`api-size.md` 4.4, `feat-adv.md` section 9) and the doors' locks (AS-7).

## 4. `query` and `queryable`

`feat-query.md` section 4 rules each behaviour; listing: section 1's 22,943 and 14,898.

| id | behaviour | zenoh-pico 1.10.2 | wz bytes | ruling, status |
|---|---|---|---|---|
| Q-1 | a get is one leg a face, each with its Final, and a face that goes ends its legs | one pending get counting its Finals (`src/net/primitives.c` @ `_remaining_finals`) | about 6,200 (`feat-query.md` O1: `hold_leg`, `end_leg_now`, `leg_callback`, `LegSink`) | no ruling: `query-face-legs`, a restructure of the get plane (`feat-query.md` O1), that lane's |
| Q-2 | the replies of a query's callbacks held to leave with its Final | each reply sent as it is made | 0 in the twin | switched: `query-replies-with-final` (O2) |
| Q-3 | a build that only asks owes an unanswerable Query its Final | the Query dropped unread | 5,632, in a build without `queryable` only (not the twin) | `query-final-unanswered` (O3), lands with that lane's Q6 |

## 5. `peer`

`feat-peer.md` section 4.1 rules each behaviour.

| id | behaviour | zenoh-pico 1.10.2 | wz bytes | ruling, status |
|---|---|---|---|---|
| P-1 | a stateless acceptor's sealed cookie | an empty cookie | 0 in the twin | switched: `accept-cookie` (W1) |
| P-2 | one link to a node that dials and is dialled | both kept | 0 in the twin | switched: `link-admission` (W2) |
| P-3 | a `udp/` listener | none on POSIX | 0 in the twin | switched: `udp-listen` (W3) |
| P-4 | a peer's Interest on a unicast face answered | none (`src/session/interest.c` @ `// Nothing to do on unicast`) | 0 by the profile, but on in the twin through `group` | switched as `interest-answer` (W4); the twin's leak is M16 |
| P-5 | each face's own send place | one transmit lock for every peer | 0 in the twin without `threads` | switched: `face-send-places` (W6); with `threads`, see T-1 |
| P-6 | the faces and every table's rows read from the config at the open | fixed at build (`Z_LISTEN_MAX_CONNECTION_NB`) | 10,000 to 18,000 (`feat-peer.md` W5) | no ruling: `runtime-plan` as a capability, which waits for its off form (`feat-peer.md` S3); `group` and `config-policy` keep implying it |

## 6. `multi-thread`

| id | behaviour | zenoh-pico 1.10.2 | wz bytes | ruling, status |
|---|---|---|---|---|
| T-1 | each face's own send place, taken before the session's lock, wherever a read task sends beside the program's calls | one transmit mutex a transport (`src/transport/common/tx.c` @ `_z_transport_tx_mutex_lock`) | `wz-capi-coop/build.rs`: `threads` turns `wz_face_places` on whatever `face-send-places` says | to read: whether the read task's sends need a place apart, or one place under the session's lock is enough, as zenoh-pico's; if one is enough, `threads` stops implying it and P-5's switch decides alone (section 8, FP-T1) |
| T-2 | the doors' typed locks taken in line | `_z_mutex_lock`, a call | `wz-host-sync` 16,886 | form: `api-size.md` AS-6, AS-7 |

## 7. `connectivity`

`feat-conn-scout.md` section 5 rules each behaviour; listing: section 1's 10,098.

| id | behaviour | zenoh-pico 1.10.2 | wz bytes | ruling, status |
|---|---|---|---|---|
| C-1 | a listener's history read outside the engine's lock | the history replayed under the transport's peer mutex | the told rows (M9 and the links') | **kept by the owner's ruling (`feat-conn-scout.md` K3, DEC2)**: the off form deadlocks or inverts a lock order |
| C-2 | the same events of a transport's arrival and departure | `src/transport/multicast/rx.c` @ `_z_connectivity_peer_connected(`, and the unicast's | the doors' `connectivity.rs` 8,683 | the same work; its form is `feat-conn-scout.md` CN1 to CN4 |

## 8. Steps

Each step is a switch in the form the capabilities have (`deploy/wz-config.toml` with
`upstream_off = ["zenoh-pico"]`, `deploy/Kconfig.capabilities`, the feature lines of the
manifests, a row of `contract-switches.md`, the release profile's line and
`pico_windows_package.RELEASE_BEHAVIOURS` with its rows in `deploy/pico_host_ceiling.json`), with
a test that the off build carries none of it, or the premise read false and said here.

| step | change | bytes, expected (`pico-api-coop-nostd`) | receive Ir | held by |
|---|---|---|---|---|
| **FP-M1a (landed)** | M16: a link's peer's Interest is answered only where the capability `interest-answer` is on, not wherever the build joins a group: `group` stops implying `wz-capi-coop`'s `interest-answer`; the engine's answer on its links (`settle_faces`' links, a link's Interest handed to the core's answer) reads that crate's feature, where it now reads the core's statement (`wz_interest_answer`), and a link's Interest is dropped before the core's dispatch where the feature is off, as zenoh-pico drops it on unicast | -300 to -800: `settle_faces`' link loop and its two calls, less the drop's compare | a link's Interest: one compare, then dropped; a data record: none | a twin-form test that a link's Interest is not answered while a group's member's is; the off build's absence of the link loop (`nm`) |
| **FP-M1b (landed)** | M15: a member's Interest is answered for what is declared now and not kept, as zenoh-pico's multicast answers it; keeping it (the future half) a capability of its own, off in the preset, on in the release | with FP-M1a, the peer's Interest rows and their reconcile leave the twin: -3,000 to -4,000 (section 2's M15 bodies) | none: the answer is a control record's | the group's tests of an Interest of each kind, current and future, in both builds |
| FP-T1 (read, section 9.3) | T-1: `threads` need not imply `wz_face_places`; the off form in a threaded library is one send lock of the session | - | - | - |
| FP-T1b | T-1's off form built: `threads` stops implying `wz_face_places`, and `face-send-places` off in a threaded library sends every face under one lock `S` (`feat-peer.md` W6, second arm) | -4,000 to -7,000 (`feat-threads.md` section 2, the publish's legs per face) | none: no receive reaches a send place | the engine's congestion tests and `one_thread`'s put tests in the threads form, both forms |

FP-M1a is first: it holds the twin to D-API-1's profile (the twin was to carry no wz behaviour),
touches the engine alone, and FP-M1b reads its rows only once no link keeps them. The core's
statement `wz_interest_answer` stays the engine's reading of whether the core keeps a peer's
Interest rows (`wz-capi-coop/build.rs`): Cargo unifies the core's features across the graph, so a
group's `session-multicast` turns the core's on while the engine's capability is off, and the
engine then answers its groups and drops its links' Interests.

## 9. Steps landed

### 9.1 FP-M1a: a link answers a peer's Interest only with `interest-answer`

- `wz-capi-coop`'s `group` no longer lists `interest-answer`. The session core still answers
  wherever the build joins a group (`session-multicast` turns the core's `interest-answer` on), so
  the engine's `wz_interest_answer` (the core's statement, `build.rs`) is on in the twin as before.
- Where the core answers and the engine's `interest-answer` is off, a link drops a peer's Interest
  unread before the core's dispatch: `RecordActions::DROPS_INTERESTS` (true for a link's actions,
  false for a group's replies) and `lent_interest` in `FaceRecords::dispatch` (both forms of the
  read), and in `FaceDispatch::event` where links are tasks (`wz_round`). A group's member's
  Interest is answered as before.
- `Core::settle_faces` settles the groups; its links' part is `Core::settle_links`, out of line and
  compiled only with the engine's `interest-answer`. `capability_cost_gate.py` forbids
  `LINK_INTEREST_ANSWER` (`wz_capi_coop::engine::Core..::settle_links`) in `pico-api-coop-nostd`;
  its control is pending (`CONTROL_PENDING`) until a case builds the pico library with
  `interest-answer`.
- Since `docs/design/d4-declarations-once.md` D4.5 a link's Interest is answered in its own arm
  (`Dispatch::answer_link_interest`, `replay::answer_link`) and no settle is left:
  `LINK_INTEREST_ANSWER` is in `REMOVED`, forbidden in every case of the engine, and a build
  without `interest-answer` drops a link's Interest unread, the preset among them.
- Tests: `a_subscriber_declared_after_a_peers_interest_is_answered_by_the_declaration` runs with
  the engine's `interest-answer` (it was the core's statement), and
  `a_build_without_the_answer_answers_no_interest_on_a_link` without it (it was without the core's
  answer), so it now holds a build that listens and joins groups, the twin's form, where the core
  answers and the link drops the Interest: red if `DROPS_INTERESTS` is false for a link or the drop
  leaves the link's dispatch. Section 9.4 widened it to every build where the core answers. The router stand-in answers token Interests itself where the core
  does not (`answer_token_interests`, gated on `not(wz_interest_answer)`, which was the engine's
  feature and answered twice in a graph where only the core's was on).
- Bytes, expected and not measured: `pico-api-coop-nostd` -300 to -800 (the links' settle loop
  and its holder's closure, 353 in section 1's listing with its two call sites, less the drop's
  compare in the link's dispatch); the client cases link no group and are unchanged to the byte.
  Receive Ir: a link's data record none (the drop is one compare on a non-Push record, after the
  Push test), and `pico-client-coop-nostd` compiles none of it.

### 9.2 FP-M1b: a member's Interest is kept only with `interest-future`

- The session core's answer is split in two features. `interest-answer` answers a CURRENT
  Interest with one declaration for each subscription it reaches and its `DeclareFinal`, one chain
  staged whole or counted (`InterestSide::stage_concrete_chain`), and keeps nothing: a FUTURE-only
  Interest and a cancellation stage nothing, and an AGGREGATE one is answered by subscription, as
  zenoh-pico's multicast answer reads neither flag. `interest-future` (implies `interest-answer`,
  in the core's default) keeps the row: the FUTURE pushes (`push_registered`, `reconcile`), the
  AGGREGATE reply (`SubInterestReply::Aggregate`) and its retraction, the retire on a cancellation,
  the rows' pools (`InterestRows`, `KEEPS_INTEREST_ROWS`) and their quotas. A group's
  `session-multicast` turns on `interest-answer` alone; every crate that names the answer for a
  node's links (`wz-session-lwip`, `wz-session-mcu`, `wz-runtime-tokio`, `wz-runtime-coop`, and
  `wz-capi-coop`'s `interest-answer`) names `interest-future`, since a client's write filter asks an
  AGGREGATE Interest whose answer resolves through the kept row.
- The core states `interest_future` beside `interest_answer` (`links = "wz_session_core"`), read by
  `wz-capi-coop`'s build script as the cfg `wz_interest_future`, which gates the registry's
  reconcile of a face's kept Interests (`Registry::reconcile_subscribers`, `reconcile_face`).
  `capability_cost_gate.py` forbids `reconcile_face` in `pico-api-coop-nostd`, its control pending
  as `settle_links`' is. Since D4.5 a kept Interest filters each declaration as it is told
  (`SubscriberPeer::ask_declared`, `ask_retracted`) and `KEPT_INTEREST_RECONCILE` is in
  `REMOVED`.
- The capability `interest-future` (`deploy/wz-config.toml`, `Kconfig.capabilities`, the
  zenoh-pico defconfig `n`, `host-peer-ext` and `host-peer-raweth` `y`, `host-client-tcp-query`
  `n`), `interest-answer` implying it; `wz-capi-pico`, `wz-capi-core` and `wz-fuzz/pico-ext` name it,
  `RELEASE_BEHAVIOURS` and two rows of `deploy/pico_host_ceiling.json` hold it, and
  `contract-switches.md` C73 is its row. The generated `statement_vectors.json` is left to
  `wz_config.py --write`; `Kconfig.capabilities`, the defconfig and `items_generated.rs` were
  written as the generator writes them.
- Tests: `pubsub::current_answer_tests` (a build with `interest-answer` and without
  `interest-future`): `a_current_interest_is_answered_by_subscription_and_keeps_nothing` (an
  AGGREGATE CURRENT and FUTURE Interest answered by its one matching subscription and the `Final`,
  and a later subscription staging nothing; red on a future push staged in that build) and
  `a_future_only_interest_and_its_cancellation_stage_nothing` (control: a CURRENT Interest asked
  after them is answered). Every test that reads a kept row (the FUTURE pushes, the AGGREGATE form,
  `interest_count`, the rows' pools and key arena) is gated on `interest-future`; the arena test
  `the_peers_interest_pool_is_laid_out_only_where_the_build_keeps_their_rows` reads
  `wz_interest_future`. In the twin's form (a group without `interest-answer`) the group suites of
  `wz-capi-coop` run the CURRENT answer alone (`a_write_filter_asks_the_group_and_a_members_answer_opens_it`).
- Bytes, expected and not measured: `pico-api-coop-nostd` -1,500 to -2,500 (section 2's M15
  bodies: `InterestSide`'s rows and reconcile, `SubscriberPeer`'s kept half, `reconcile_face`, the
  AGGREGATE arms of the drain; the CURRENT chain and `drain_declare_replies` stay); the client cases
  link no group and are unchanged. Receive Ir: none, or lower where a run of Pushes settles its face
  (`Registry::settle` no longer reconciles in the twin).
- Measured by the main session at the step's regeneration: the API twin's text 677,211 -> 670,573
  (-6,638 B, beyond the expected range: the kept half's drain arms and pools went with it), whole
  text 751,043 against zenoh-pico's 504,559 (1.4886); the client cases unchanged.

### 9.4 FP-M1b's reds, each repaid where it arose

- `InterestSide`'s AGGREGATE chain counted its room as `replies + 1`, a sum
  `arithmetic_side_effects` refuses in the non-test build (`declare-subscriber`,
  `declare-undeclare`, the `heap` set); it counts it saturating, as the concrete chain and every
  other room of the crate does. No behaviour moves: `replies` is 0 or 1.
- `the_engines_answer_is_compiled_where_the_session_core_answers` held `wz_interest_answer` to
  `KEEPS_INTEREST_ROWS`, which FP-M1b made the core's `interest-future`; a group's build
  (`std,group,app-transport`) answers in the core without keeping, and the statement failed. The
  core now states its answer as `pubsub::ANSWERS_INTERESTS` (`cfg!(feature = "interest-answer")`,
  the fact its build script states as `interest_answer`); the test holds `wz_interest_answer` to it
  (a group answers where the core does; red if `build.rs` relays the engine's own feature, as a
  group's build would then answer in the core and not in the engine) and `wz_interest_future` to
  `KEEPS_INTEREST_ROWS` (red if `build.rs` relays the engine's `interest-future`). The link's half,
  that a link answers only with the engine's `interest-answer`, is held by behaviour:
  `a_subscriber_declared_after_a_peers_interest_is_answered_by_the_declaration` with the feature,
  and `a_build_without_the_answer_answers_no_interest_on_a_link` without it, now compiled wherever
  the router stand-in's ask is (`any(wz_interest_answer, listen)`, the ask's gate moved to it), so a
  group's build without `listen` runs the link's drop too.
- `engine::get`'s tests named `std::sync`, which a build without `std` has not
  (`group,query,queryable,liveliness,connectivity` with no default features); the base of the lane
  had it already. They take `Arc` from `alloc` and the atomics from `core`, as the rows they test
  do, and run in that build.
- Bytes and receive Ir: none. The first is a saturating add on a cold path the optimiser folds
  (`replies` is a 0 or 1 the branch above chose), the others are tests and a constant.

### 9.3 FP-T1: whether `threads` must give each face its send place

Read: it need not. `crates/wz-capi-coop/build.rs` gives `wz_face_places` wherever `threads` is set
because the threaded off form was not built, not because a threaded library needs a place per face.
`feat-peer.md` W6 (the second arm) argues the threaded off form: one send lock of the session, `S`,
taken before the session's lock by every operation and put, and by the read before it carries out
an owed change of a face's place; every wait is then in the order read slot, `S`, session's lock,
so no cycle and no deadlock, and a put waits behind another send and never behind a read, as
zenoh-pico's put waits for its transmit lock (`src/transport/common/tx.c` @
`_z_transport_tx_mutex_lock(`). The owner's principle of 2026-11-27 puts it in the zenoh-pico
preset off; `contract-switches.md` section 2.1 names it. Building it moves the threaded read's
waits on a face's place under `S` and is step FP-T1b (section 8), with the threaded read's tests in
both forms; until it lands the preset's library keeps each face's place (C26 in effect on).

### 9.5 The reds of FP-M1b's repayment, each repaid where it arose

- `InterestSide`'s AGGREGATE chain bound `replies` to a bare literal, so its saturating add had no
  type to call it on (E0689) in every build with `interest-future` (the declaration-subset clippy,
  `wz-capi-pico --lib`, the heap and slot sets). The binding is `usize`, what `has_room` takes.
- In `wz-capi-coop` with no default features
  (`group,query,queryable,liveliness,connectivity`): `liveliness_subscriber_numbered` and
  `Owed::len` were test-only helpers whose one reader is a host test (`tests`, and the registries'
  tests that run a router stand-in), all behind `std`; they carry that gate now, as does
  `Owed::is_empty`'s test half under `wz_round`. The base of the lane has the same gates; the set
  compiled only as far as `engine::get`'s tests before 9.4.
- The same set's integration tests (`engine_rows`, `no_engine_rows`) link the runtime without a
  host lock, so its critical sections had no implementation. The crate's test builds take
  critical-section's std one as a dev-dependency, as `wz-runtime-coop`'s and `wz-runtime-posix`'s
  tests do; a build with a host lock reaches none of it.
- `declare-undeclare`'s public sites in `wz-session-core` are all `all(interest-future,
  declare-undeclare)` since FP-M1b, the retraction of an AGGREGATE answer reading the kept row, so
  the census's deferral word for it is `compound-cfg` (`scripts/lib/feature_gate_diagnostic.py`).
- Bytes and receive Ir: none. A type annotation, cfg gates of test code, a dev-dependency and a
  census row.
