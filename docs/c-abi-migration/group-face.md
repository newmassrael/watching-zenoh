# A group is a face of the one session: its row, its send place, and its end state (group-face)

Status: design, 2026-11-30, lane grp-face-1130, written on `aaba9523d4` from the lane branches
named in section 4. Plan row A (the group a face of the one session, L3) and U5 (the group to its
end state) of the byte plan for `pico-api-coop-nostd` (the twin) under zenoh-pico's 280,287 B. It
extends `twin-sessions.md` (MC1 to MC8), the group rows lane (R1 to R4), `mcast-tx1.md` (F7, the
group's send through the links' writer) and `transport-l2.md` (TR1 to TR6), and applies
`docs/c-abi-architecture.md` P1 (one fact, one owner), P2 (sans-I/O core), P3 (region memory),
P5 (static composition), P7 (one session lock at the facade) and 8.8 (the read of a group). Nothing
here was built or measured by this lane: every figure is a reading named beside it or an estimate
that states its basis.

## 1. What the group still is beside the faces

The steps landed since `twin-sessions.md` section 2 was read (MC1 to MC5d, seam 3, one fragment
stage, TR1 to TR2c, TR4's group side, the member table shared while it hands out, the group's row of
an arena table) left one receive walk, one sink, one transmit walk and one lease rule for a group
and a link. What is still a second form, read on the lane tip `b64939998d` and on K1b's
`6538d56277`:

| fact | a link's | a group's today | holder (file @ item) |
|---|---|---|---|
| the face's record | `Face` in L0's face table: `link`, `life`, `replay`, `facts`, `set` | the same record made by `Face::group_in` with `Link::Idle` and a life that never leaves `Idle`, read as a link that never came up by every walk that does not ask `group_at` first | `crates/wz-capi-coop/src/engine.rs` @ `unsafe fn group_in(` (K1b) |
| the face's protocol state | the link's session in the read slot and its actions | `GroupFace` (declarations, row, rejoin, stage, link, seat, pace, waits, cells, replies) in a second table, `TransportState::groups` (`GroupTable`, a row per config group: `GroupSlot` = held join, `GroupPlace`, `GroupRow`, member place), found by place through `group_at` | `crates/wz-capi-coop/src/engine/group.rs` @ `pub(super) struct GroupSlot<`, @ `pub(super) struct GroupFace<` (lane tip) |
| the send state | the wire in the face's send place (`DirectFace::site`, `FaceSite<DirectLock, DirectParts>`), taken before the session's lock, one per face | `GroupTxCore` (the `GroupTx`, the driver, `Cell` counters) and `GroupLinkCell` placed in `GroupRow`, reached through `GroupTxStage::at` pointers by every path, under the session's lock | `crates/wz-session-mcu/src/group_drive/tx_state.rs` @ `pub struct GroupTxCore<` |
| a publish's leg | each face's leg under that face's place alone (`Held::Alone`) | every group under the take that decides the publish, under the session's lock, marked at `GROUPS_LEG` | `engine.rs` @ `fn put_on_groups(`, @ `fn publish_to_groups(`; `engine/direct.rs` @ `pub(super) const GROUPS_LEG` |
| the batch window | each face's window under its place | `batch_groups` under the session's lock | `engine.rs` @ `fn batch_groups(` |
| the step and its due | the row's turn (`face_turn`), its pump in `DirectSlot::pump` | `group_turn`/`step_group` over `DirectSlot`'s group column and `GroupPump`, a seat owed by the join to the read slot (`GroupSeat`, `seat_group`), `poll_groups`/`upkeep_group` for the rejoin | `engine/direct.rs` @ `fn group_turn(`, @ `fn seat_group(`; `engine.rs` @ `fn upkeep_group(` |
| the open | `place_link_session` in the row's slot | `join_group`/`group_joining`/`GroupFace::made`, the arena's second table (`lay_group_rows`) | `engine.rs` @ `fn join_group(`; `arena.rs` @ `fn lay_group_rows(` |
| a frame's gate | `admit_head_in_place` over the link's `PeerRx` | `ingest_frame_by_src_qos` / `ingest_fragment_by_src_qos` over the member's `PeerRx` | `crates/wz-session-core/src/drive.rs`, `multicast_dispatch.rs` |

The Windows multicast lane read the cost of the third and fourth rows (`docs/size/win-budget/ir-multicast.md`
7.12 on `win-mc-1129`): a put sends to each group with the session held, so the host's looped-back
datagram woke the read thread while the publisher still held the lock; its R1 to R3 took the read's
take of the session off an own datagram, and left the send under the lock, because the group's whole
send state (the stage, `Rc` over `Cell`s and `RefCell`s, its driver, its link) lies in `Core` and is
reached by the publish, the reply sinks, the JOIN beacon, `offer_held`, the batch window, the
declarations and asks, and the stats readers. A lock of its own beside that design would be a data
race wherever a path is missed. This note moves the state instead, so no path can reach it but
through the group row's send place.

## 2. zenoh-pico's form

One transport type is a union of the kinds (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h`
@ `_z_transport_multicast_t _multicast;`, inside `} _z_transport_t;`), so a session's transport row is
as large as its largest kind. Each kind's common part holds one transmit lock
(`transport.h` @ `_z_mutex_t _mutex_tx;`), taken blocking for a blocking congestion control and by a
try for a droppable one (`transport.h` @ `static inline z_result_t _z_transport_tx_mutex_lock(`;
`src/transport/common/tx.c` @ `cong_ctrl == Z_CONGESTION_CONTROL_BLOCK`), never the session's mutex: a
put on a multicast transport is written on the caller's thread under that transport's transmit lock.
A member is a peer whose common part is a unicast peer's (`transport.h` @
`} _z_transport_peer_common_t;`), handed to the session's one handler.

## 3. The target: the group's row

A group is a row of the face table whose kind is `Group`. Its link is the closed set's group
driver (MC4c, U3 G1 and G2), its peers are its members, and its three halves are the halves every
row has, each under the lock that guards it (`u1-one-session-core.md` 3.3 on `u1-core-1129`):

| half | where | a link row holds | a group row holds | guarded by |
|---|---|---|---|---|
| session | the record in L0's face table (`Face`) | `link`, `life`, `replay`, `facts`, `set` | `set` and a `group` column: the config's row, what the session tells it (`GroupDeclarations`), the rejoin due, the keyexpr ask owed, the query generation, the member table's place, the join's cells | the session's lock |
| read | the row's read slot (`DirectSlot`) | the link's pump, records, Router, dial | the group's step (`GroupPlace`'s session, `GroupStep`) over the same Router, its receive half, its due word | the row's read slot |
| send | the row's send place (`DirectFace::site`) | `DirectParts { wire }` | the group's transmit parts: `GroupTxCore` over the group's driver and the `GroupLinkCell` it sends on | the row's send place |

The kind is data of the row: a `RowKind` column (`Link`, `Group`) where `group` is built, nothing
where it is not, so the client's rows, its walks and its matches do not change by a byte. Every walk
that reads a row as a link (`poll_face`, `links_settle`, `faces_full`'s count, the close's
`keep_dial_only`) asks the kind, not a second table; `Face::group_in`'s idle link and idle life go.
The transport's second index of the groups goes: `TransportState::groups`, `GroupRows`,
`TransportFaces::Groups` and `group_at`/`group_at_mut`. A group is found by its face row, which
holds a handle column on the group's row of the table of groups (3.3).

### 3.1 The send place is the one way to the group's transmit state

The row's send place is the group transport's transmit lock, as zenoh-pico's `_mutex_tx` is. What
every face has is the place, the serialization point a sender takes; the group's transmit state
(`GroupTxCore`: its sequence numbers, its batch, its declarations, its link cell) is what a group
alone has, and lies in the group's row of the table of groups (3.3). The place holds the group's
send part, a handle on that state (`GroupTx`, over `GroupTxStage::at`) and the link's send half,
and no other path holds the handle: the only way to the state is a hold of the place
(`FaceSite::hold_send`, `lend`, `try_lend`), which is what makes the move total rather than a lock
some path may miss. The session's pace the state waits with is one value in the session's state
that each join reaches by a handle counting nothing (`PaceRef`), no `Rc`. Each path then holds:

| path | today | after | lock order |
|---|---|---|---|
| a publish's group leg | every group under the deciding take of the session (`put_on_groups`) | the row's leg as a face's: `Held::Alone` on the group row, the session let go of first (`put_leg`'s path); `put_on_groups`, `publish_to_groups` and `GROUPS_LEG` go | send place alone |
| an operation (announce, retract, a filter's Interest, an ask) | the group's leg under the session's lock | the operation's hold of every face's place (`FacesMark`, `Held::Every`) takes the group row's too, before the session's lock; a send to a row the hold does not keep is a try (`send_through`) | send places, then the session |
| a reply the step answers a member with (a query's reply, an Interest's declarations, a keyexpr ask's answer) | the stage, at once, under the session's lock | offered at once under the session's lock, never queued (G7): an Interest's answer the socket refuses stops there, with no Final, and is owed whole in the row's cells (one owed ask a row), written again whole by the walk after the turn, Final last; a second Interest that comes while one is owed, with the owed one still refused, is answered with nothing and counted as a dropped reply; a query's Final stays in its query's row, as a link's does, and the walk after the turn sends it under the row's place, which it waits for | read slot, then send place (waited for), then the session |
| the JOIN beacon, `offer_held`, the keep-alive | the step under the session's lock | the read at the row's due, the session not taken: the place waited for, the JOIN written, the place let go of | read slot, then send place |
| the batch window | `batch_groups` under the session's lock | `batch_all`'s walk of every face's place reaches the group row; `batch_groups` goes | send place alone |
| the stats readers (`group_congestion_drops`, the transport counters) | under the session's lock | the counters are words of the session's lock kind (an atomic where each value has a lock), read with no place | none |
| the open and the rejoin | `GroupRow::place` under the session's lock | the row's open places the parts in the place (`FaceSite::hold`) with the row's read slot held, as `place_link_session` gives a link its parts | read slot, send place, session |
| the close and a lost group | the session's lock | the row's `drop_link`: the parts emptied from the place, the driver before its transport | read slot, send place, session |

The lock order of `engine/direct.rs`'s module doc stays whole: a row's read slot, then its send
place, then the session's lock; a step that holds the session takes a place only by a try, and
waits for one only with the session let go of. A callback a hand-out calls on the step's thread
may publish on the group: the step holds no send place across a hand-out (it waits for the place
only to write its queued replies out, between hand-outs), so the callback's leg takes the place as
any sender's does. Taking the place blocking is the coordinator's ruling of 2026-11-30.

### 3.2 The three forms of the engine

- **Each face its place** (`wz_face_places`: `threads` or `face-send-places`): section 3.1 as written.
  This is the form the Windows reading was taken on.
- **One place for every face** (`wz_one_send_place`: one thread, no `threads`): the session's lock is
  every row's place, the group's included; the paths are the same bodies, each try of a place
  succeeding on the form's one thread. No change of behaviour.
- **The work form** (`wz_round`): its links are reached under the session's lock and it keeps no
  face's place (`build.rs`); the group's parts lie in its row there as a link's record holds its link,
  and its task form is kept compiling with no new path. Neither measured case builds it.

### 3.3 Memory

A face row's send place holds, for a group, a handle on the group's transmit state, which lies once
per group in its row of the table of groups (`lay_group_rows`), not the state by value: a variant of
the group's transmit state in every face row's send place would put a group's columns in every face
row, which the subtype table below rejects (the coordinator's ruling of 2026-12-01).

The table of groups is the face table's subtype table, and it stays. The face table holds what
every face has (its kind, its read slot, its send place, its texts); the table of groups holds what
a group alone has (its join, its member table), one row per config group, reached from the group's
face row by one handle column and by nothing else. A face record does not carry a group's columns,
which every row would then pay for whatever its kind. What a group's row holds today that every
face has (the session's place, the reply queue) leaves it for the face row's own halves at G4, G5
and G7; the join, the member table and the group's transmit state stay in it, the last reached
only through the face row's send place (3.1).

## 4. The base the code steps sit on

The code steps sit on the integration branch `int-1130a` (entity machine E4 and E5, K1b, driver F3
and F4, U3 to its closed set, codec ADR 0171, Windows multicast) merged into this branch. The lane's
own last steps are on `twin-sessions-1128` at `b64939998d` (the group's row of an arena table, its
transport, stage and cells placed with no `Rc` per join, the member table shared while it hands
out, TR2 to TR2c and TR4's group side, merged with `transport-1129`), which was in neither
`aaba9523d4` nor `int-1130a`; the coordinator approved it for the batch and the integrator merges it
into `int-1130a`, so it arrives with the tip. G0 merges the tip and reconciles the two forms of the
group's row it then holds: K1b's record made by `Face::group_in` and found through
`transport.group_at`, and the lane's `GroupTable` found by the config's row. G1 then removes the
second.

## 5. Steps

Each step is one or a few compiling commits that delete the old path in the same commit and keep
every test. "Twin" is `pico-api-coop-nostd`, "step" its `multicast-transport` per-feature row, read by
main at each tip. The client (`pico-client-coop-nostd`) builds no group: every step is 0 B there,
held by the `RowKind` column being absent without `group`.

| step | change | deletes | waits on | twin (est.) | test, red when |
|---|---|---|---|---:|---|
| **G0** | merge `int-1130a`'s tip (with `b64939998d` in it); one group row: `group_at` reads the lane's table by the record's place | the double lookup the merge meets | `int-1130a`'s tip | the lane tip's unmeasured steps (client -393 at `2d69b73a2f`, plan section 0) | the merged tests: `tests::group`, `place_tests`, `held_table_tests`, `host_group` |
| **G1** | the row's kind column and the record's handle column on the group's row of the table of groups (3.3); the walks ask the kind and find a group by its face row | `Face::group_in`'s idle link and life, the transport's second index (`TransportState::groups`, `GroupRows`, `TransportFaces::Groups`, `group_at`/`group_at_mut`), `DirectFace::holds_group` (the kind) | G0 | -500 to -2,000 (the second index's walks and its lookups; the record grows by one handle) | a group row reads as `Group` to `poll_face`, `links_settle`, `faces_full` and the close (red if any walk gives the row a link's input or counts it as a face); `group_face_rows` (`tests/group.rs`) by the kind |
| **G2** | the send place the one way to the group's transmit state (3.1); counters as lock-kind words | `put_on_groups`, `GROUPS_LEG` and its holder mark (the work form keeps `publish_to_groups` and `batch_groups` on its session-lock paths, 3.2), the `Rc` pace | G1 | -1,500 to -4,000 (the groups' legs 2,846 read at 11-28, the batch and mark arms; less a variant arm in the face leg) | a group's publish leg finds the session's lock free inside the transport's send (a transport double that tries the lock in `try_send_to_group`; red if the leg is sent under the session); a reply the step answers while another thread holds the row's place leaves once that thread lets go, with no drop counted (red if it is dropped, or written with the session held); one past the quota is dropped and counted once; an operation's hold keeps the group row's place (red if `wire_for` of the hold's mark answers none for it) |
| **G3** | one telling and one drain (MC6, B4): a declaration's, a retraction's, a filter's and an ask's legs walk the face rows and reach a group row through its place; a member's asks drained by the face's drain into the face's sink | the group legs of each operation (`ask_groups_for_keyexprs`, `ask_group_for_keyexprs`, `send_join_on_groups`'s walk, the groups' arms of declare, retract and filter), `GroupKeyexprAnswers`' own drain, `MulticastReplySink`'s second drain instance | G2 | -2,000 to -4,000 (P5 10,830 at 11-28, less what the lane tip took: the entity's and filter's group lists) | a declaration reaches a face and a group by one walk (one send each, counted; red if the group is told by a second walk or twice); a member's ask is answered through the face's drain (red if the answer bypasses the row's place) |
| **G4** | one wait and one read (MC7, B3), on the read's one seat (U4's one reader, which deletes `KeptWaits`, `quiet_pass`, `pass_on_kept`): the row's turn one body over the kind; the rejoin the row's life, its time the group row's due, which a read's wait reads as every face's | `group_turn`, `step_group`, `turn_rows`' group branch, `poll_groups` outside the work form, `upkeep_group`'s second entry, `Core::dues`' group arm, `read_awaited`'s own lend | G1, U4's one reader | -2,500 to -5,000 (P4 12,287 at 11-28, less the win-mc and base reads that took the group's own walk) | `a_quiet_read_reads_a_face_and_a_group_in_one_run` (`tests/host_group.rs`) by the one turn; `a_lost_group_is_joined_again_at_its_rows_due` (`tests/group.rs`, committed ignored and red until G4: the row's due holds the join again's time) |
| **G5** | the open in place (MC8, B5), and the row's pump column one sum (5.3): a join is the row's open, the link the stack's typed group (U3), the parts placed in the send place, the step in the read slot, the first JOIN sent; a rejoin replaces them in place | `group_joining`, `GroupJoining`, `GroupParts`, `GroupSeat`, `seat_group`, the read column's `group: Option<GroupPump>` beside the link's pump, `GroupPlace::build`, the table of groups' columns of what every face has (the session's place, the send parts; the replies are G7's); the open's adapters of 5.2 (`GroupSessionSeed`, `FaceCells`, `GroupLabel`, `GroupEnd`, `GroupTurn`) | G2, G4 | -7,500 to -14,500 (P1 24,822 and P8 9,191 at 11-28 against 5,970, less U3 G1 and G2's 1,739; and the open's share of 5.2's adapters) | a join places the row's parts where they lie and its JOIN leaves before any frame (red if a frame precedes it); a rejoin drops the old driver before its transport (the lane tip's `place` test, moved); the region plan lays the table of groups with the join and the member table alone |
| **G6** | one frame admit over `PeerRx` (TR3's group side, B2's rest): a link's and a member's frame and fragment gated by one body | `ingest_frame_by_src_qos`'s and `ingest_fragment_by_src_qos`'s gates beside `admit_head_in_place` | none (session core) | -800 to -1,500 (TR3's estimate) | the same SN sequences give a link's and a member's `PeerRx` the same verdicts (table-driven; red if either arm judges a stale, a gap or a wrap otherwise) |
| **G7** (landed as one commit on `g7-1205`) | a group's replies take the link's rule: nothing is queued. A member's Interest answer the socket refuses is owed whole in the row's cells (`RowCells::owe_answer`, one owed ask a row, its key in a `KeyexprBuf`) and written again whole by the walk after the turn (`GroupNotes::answer_owed`), Final last; a second Interest while the owed one is still refused is answered with nothing and counted as a dropped reply. A group's query Final stays in its query's row (`RecordActions::keeps_finals`) and the walk sends it through `GroupTx::offer_final`. The read waits for a place a publisher holds on a full socket, the link's rule too | `ReplyTable`, `ReplySlots`, `QueuedReply`, `RowReplies`' queue, `drain_group_replies`, `GroupFace::replies_queued`, the arena's group reply span (`ArenaPlan::lay_group_replies`, `ArenaLimit::MaxMulticastReplies`) | G2, G4 | `GroupRow` 26,344 B before and after (threads form; the owed ask offsets the reply handle); the span of 8 x (56 + batch) B a group is gone | `owed::an_answer_the_socket_refuses_part_of_is_owed_and_written_whole_with_one_final` (red if the answer goes on past a refusal), `owed::an_interest_that_comes_while_an_answer_is_owed_is_dropped_and_counted` (red if the second is answered), `owed::a_final_the_socket_refuses_stays_in_its_row_and_leaves_on_a_later_walk` (red if a group's Final is sent at once), `the_arena_lays_no_span_of_queued_replies_for_the_groups` |

Open after G7: the coop engine no longer reads the session's `MAX_MULTICAST_REPLIES`; the lwIP
session (`wz-session-lwip`'s `multicast_drive`) still queues replies by it. Whether lwIP keeps
its queue or takes the owed rule is open, owned by the coordinating session.

Order: G0, G1, then G2 and G4 (independent, both on G1), G3 on G2, G5 on G2 and G4, G7 on G2 and G4. G6 touches only
the session core and may land at any point. Sum of the ranges: -19,300 to -37,000 on the twin from
the merged G0 point; the plan's A row (-47,300) was priced from `1a462b7ffa`, before MC5c seam 3, the
one fragment stage, TR1, TR2 and the lane tip's rows landed, so main's reading at G0 says how much of
A is left for G1 to G6.

**G6's acceptance, fixed before its code (2026-12-03).** What is one: the head of a `Frame` or a
`Fragment`, a link's or a member's, is judged by one body, `PeerRx::admit_head` over one value of
what the gate reads (`RxHead`: the priority, the channel, the wire SN), on the row's gates and the
row's ring. A link reaches it from `admit_head_in_place` through the session's door; a member
through one door of the dispatcher for a frame and a fragment alike, which answers the gate's whole
verdict (`RxAdmit`) with the member's row and ring, and replaces `ingest_frame_by_src`,
`ingest_fragment_by_src`, their `_qos` twins, `FrameIngest` and `FragmentIngest`. What stays each
transport's, and why:

- where the receipt is stamped: a link's on the link's own stamps (a session that aggregates links
  keeps a lease per link), a member's on its row (`PeerRx::heard`); both before the gate, as
  zenoh-pico marks the peer received before its SN check
  (`vendor/zenoh-pico/src/transport/multicast/rx.c` @ `entry->common._received = true;`);
- what a verdict does: a link ends on a priority its session did not negotiate and, under
  `reliable-gap-reconnect`, on a reliable gap; a member's stale head is dropped, its fragment's
  chain aborted, and a gap passes, as zenoh-pico's `_z_multicast_handle_frame` does. No member is
  reconnected, so the member arm takes neither of the link's reactions.

Tests, each with what turns it red:

- `a_link_and_a_member_judge_one_sn_sequence_alike` (wz-session-core): a link seeded by its
  admitted Open and a member by its JOIN, on the seven-bit ring with the same next numbers, judge
  one table of heads (the next, a duplicate, a step back, a gap, the edge of half the ring, a step
  past it, a step across the ring's seam, the other channel) with the same verdict at every step;
  red if either arm judges a stale, a gap or a wrap otherwise.
- the member's frame and fragment tests of `multicast_dispatch`, moved onto the one door with
  each verdict named (`frame_sn_half_window_rule` names the gap it admitted); red if a stale head
  stops refreshing the member's lease, or a fragment's verdict leaves the frame's ring.
- the link's `rx_sn_gate` tests through the session's door, their verdicts unchanged.

### 5.1 U5: the group to its end state

What the feature keeps after G6 (`twin-sessions.md` section 5): the link at U3's form, the JOIN (its
encode, decode, judge and beacon), a member's admission and lease (TR4, one rule), D3's member scope
(the owner's), D2's hold (off in the preset), the demultiplex by address: 15,000 to 21,000 B for the
step against zenoh-pico's 11,244. The steps past G6:

| step | change | deletes | twin (est.) |
|---|---|---|---:|
| U5a | a member's departure, arrival and change told through the face plane's untold per peer row (the record's `untold` for its peers), not the join's `MemberEvents` | `MemberEvents`, the members' second untold | -1,000 to -2,000 |
| U5b | a member's keyexpr ask answered by the session's one Interest answer over the group row's set, not the group's own answers table | `GroupKeyexprAnswers` and its join cells | -1,500 to -3,000 |
| U5c | the member's and the group's machines rows of the one transport chart (TR6, SCE ADR 0168): the member table's per-row engine instance compiled out | `multicast_peer`'s and `session_fsm_multicast`'s table-engine instances | -3,000 to -5,000 (row M, `transport-l2.md` section 2) |

U5a and U5b are this lane's after G5; U5c waits on the SCE pin that compiles the chart.

### 5.2 The 12-01 size reading and what it adds to the steps

Main's size analysis of 12-01 (not measured by this lane) found two seams the steps above did not
name:

- R2: `wz_capi_coop::engine::group` grew from 9,241 to 15,559 B since `multicast-parity.md`'s
  reading. The group step's three trait parameters (`GroupLink`, `GroupHost`, `GroupChains` in
  `crates/wz-session-core/src/group_step.rs`) carry about seventeen adapter types in
  `crates/wz-capi-coop/src/engine/group.rs` that no plan named: `StepLink`, `SendsHost`,
  `RowSends`, `GroupSide`, `RoundReceive`, `DriverPace`, `RowDue`, `GroupNotes`, `GroupLent`,
  `GroupReads`, `GroupSink` (the step's), `GroupSessionSeed`, `FaceCells`, `GroupLabel`,
  `GroupEnd`, `GroupTurn` (the open's and the turn's), and `ReplySlots` with `RowReplies` (the
  replies'). The step's adapters go with U5-6 (`u456-advanced-group-kinds.md`), which walks a
  member's datagram by the face row's one walk and so leaves the step no trait parameter to adapt;
  the open's and the turn's go with G5; the replies' with G7. The G steps were priced against
  12.2 KB of the group's bodies and are priced here against 18.9 KB: G5's range takes the open's
  share of the adapters, U5-6's the step's, and G7 is new. The shares are set by the adapters'
  count, not read per symbol: main's reading at G4's tip replaces them.
- R1: a group's replies are written and waited for by rules of their own (`MulticastReplySink`,
  `MulticastReply`, `MulticastReplyEnqueue`, `ReplyTable`, `ReplySlots`, `RowReplies`,
  `owe_final`, `drain_group_replies`, about 6.4 KB). They take the link's writer and its wait rule
  as G7, after G2 and G4, which set the lock order a reply's write keeps (the row's send place, then
  the session's lock). The out-of-line reply encoder of `f18ae37323` (`RowReplies::enqueue_reply`)
  is interim until G7 deletes it with its table.

### 5.3 The row's pump column, one sum keyed by the row's kind

A row's read column holds today a link's pump (`LinkRx::pump`, written exactly while the row's
records are held), the group's session beside it (`LinkRx::group`, an `Option<GroupPump>` built at
the group's first seat), and the row's kind in the marks word of its read half (`FaceMarks`, set by
`PumpRows::hold_face` and `hold_group`). The kind's one owner is the marks word: a walk reads it
with no read slot, to decide whether to try the slot at all (`turn_rows`), so the column, which
lies behind the slot, cannot own it. The end state is one column whose variant the marks' kind
selects, a link's pump or the group's session, and whose presence within the kind is the column's
own state (a link placed, a group seated), with no `Option` or bit beside it.

That needs the group's session split in two, which G5 makes:

- the row part, made with the row as the join makes its face (`Core::join_groups`'s `hold_group`):
  the runtime and the session's clock, the row's due word, the place of the group's session in its
  row of the table of groups and the handle on that row (`GroupPump`'s `runtime`, `clock`,
  `row_due`, `place`, `slot`);
- the join part, from each join's seat: what the read notes each event against and hands each
  record out with (`GroupReads`, `GroupRecords`), the seat's seed built in the place.

A Group row then holds the row part from its marking, and "the group is seated" is the row part's
own state, as "the link is placed" is the link column's. A union keyed by the marks with two
presence bits beside it, before that split, would be a step G5 writes again; G4 leaves the two
columns as they are and G5 makes the one.

### 5.4 G1 read against main `027519cb22`, and what it still owes

Read 2026-12-03 on main `027519cb22` (lane `g1-1203`). What G1's row names, and where each stands:

| G1 names | state on main | held by |
|---|---|---|
| the row's kind column | built: `FaceKind::Group` in the face table's kind column, written by `FaceTable::take` at the join (`crates/wz-session-core/src/face_table.rs` @ `pub enum FaceKind {`); the read's published word `RowKind::Group` (`face_read.rs`) | U1 K3, `006a5e9458` |
| `TransportState::groups`, the `GroupRows` index, `TransportFaces::Groups` | gone | `b4f45d29b0` |
| `DirectFace::holds_group` | gone | U1 S1a |
| the record's handle column | built as a stored key: `Face::group: Option<GroupKey>` in every face's record | `b4f45d29b0` |
| `Face::group_in`'s idle link and idle life | still there: a group's place holds a link record made with `Link::Idle` and the key, read as a link that never came up | **G1 below** |
| the walks ask the kind | no: `TransportFaces::is_group` reads the record's key (`holds_transport`, `face_step`); `faces_full` counts the group's record as a face; the work form's `links_settle` asks the table of groups' joins | **G1 below** |
| `group_at`, `group_at_mut` | the one lookup of a group by its face's place, through the record's key | kept, body changed below |

`ArenaPart::GroupRows` in `arena.rs` is the memory of the table of groups, which 3.3 keeps; it is not the
second index G1's row deletes, and it stays.

What G1 still does, each held by the test named:

1. **The kind column is the one owner of "this place is a group".** `TransportFaces::is_group` and its
   engine impl go. `FacePlaces` (`wz-runtime-coop/src/faces.rs`) reads a place's kind off the face
   table (`FacePlaces::kind`), and `TransportState::holds_transport` asks it. `face_step`'s group arm
   goes: a group's place holds no record (2), so the work form's `poll_face` stops at it before any
   input is read. The work form's `links_settle` asks the kind, not `GroupTable::joins`, so a group
   whose join was let go of and waits to be joined again keeps the links unsettled. A session whose
   transport is a group holds a transport (`a_session_that_joins_a_group_holds_a_transport`, red if
   `holds_transport` reads records alone).
2. **A group's place holds no link record.** `Face::group_in` and `Face::group` go; the place's record
   column stays free (`TablePlace::free`), so no walk of the faces (`faces`, `placed`) reaches a group
   and none gives it a link's input or counts it among `max_faces`. `FacePlaces::vacant` refuses a
   group's place, so no face is put where a group lies
   (`a_groups_place_is_read_as_a_group_and_lent_to_no_face` in `faces.rs`, red if `vacant` reads no
   kind). A member that listens beside its group takes `max_faces` faces beside the dial role's,
   the group not among them (`a_group_is_not_counted_among_max_faces`, red on main, where the group's
   record fills the one face `max_faces` of one admits; CONTROL: `max_faces` of none is full).
3. **The handle is the place.** The table of groups is the face table's subtype table (3.3), and a
   subtype row shares its supertype row's key: the group in row `k` of the config's groups lies at
   face place `FIRST_GROUP_PLACE + k` (`FIRST_GROUP_PLACE` is 1, the place after the dial role's),
   taken at the open before any other face, and its row of the table of groups is found from the
   place (`GroupTable::key_at`). No record holds a key, so a key and a place cannot disagree; a join
   whose place is held is refused before the stack is asked. The carrier form of D2
   (`d2-multicast-one-transport.md` 2.1, its `GROUP_PLACE` of 1 and its one-row table) is this rule
   with one group. `group_at` and `group_at_mut` stay the one lookup: the place's kind `Group`,
   then the row its place names; they read no record.
   (`a_joined_group_is_the_face_row_at_its_place_and_holds_no_link`, now red if the place holds a
   record, lies elsewhere than `1 + k`, or its kind is not `Group`.)
4. **The group row's life** (`FaceRow::life`, the session core's column) is written idle at the join
   and given no input by any walk. It is not deleted here: G4 makes it the rejoin's life ("the
   rejoin the row's life"), so its deletion as idle moves to G4, where it gains its use.

Out of G1, unchanged: the read's marks word and its writers (U1 r2 makes `FaceTable` their one
writer), the group's read slot (G5), its send state (G2).

### 5.5 G2 and G4 read against the integration tip `d15e3b5137`, and what G4 still owes

Read 2026-12-03 on `g1d2-1203` at `d15e3b5137` (G1 with D2 `4a73e701be` merged into it). G2 needs
no code: each item of its row is in the tree, held by the test named.

| G2 names | state | held by |
|---|---|---|
| a publish's group leg through the row's send place, the session let go of first | `put_on_group_rows` holds each group row's place and sends through the send part it holds (`group_leg`, `group_leg_held`); the carrier form reads the row at `GROUP_PLACE` with no walk | `a_put_on_a_group_is_written_with_the_session_free`, `a_put_on_a_group_holds_the_group_rows_send_place` |
| `put_on_groups`, `publish_to_groups`, `GROUPS_LEG` and its holder mark | gone; the work form's batch keeps `batch_groups` (3.2) | grep |
| an operation's hold keeps the group row's place | `Held::Every` over `FacesMark` reaches the group row | `an_operation_tells_the_group_through_the_group_rows_send_place` |
| a reply or a beacon owed while another thread holds the place leaves once it lets go | `drain_group_replies` and the step's sends wait for the place | `a_final_owed_while_the_groups_place_is_held_leaves_once_it_is_let_go`, `a_beacon_due_while_the_groups_place_is_held_leaves_once_it_is_let_go` |
| one past the quota dropped and counted once | `ReplySlots::keep` | `a_reply_past_the_slots_is_dropped_and_counted_once` |
| the batch window through each row's place | `on_group_rows` | `a_batch_step_on_a_group_holds_the_group_rows_send_place` |
| counters as words of the runtime's kind | `GroupTxCounts<R>` holds `R::Count` and `R::Flag` (`wz-session-mcu/src/group_drive/tx_state.rs`) | the counters' readers in `tests::group_congested` |
| the `Rc` pace | gone: a group's send waits as a link's does, in its link's own room | `a_blocking_put_on_a_full_group_waits_its_close_wait_and_closes_nothing` |

G4's row, item by item (the group's own look and its own life went with step 1 of ONE-group,
`docs/size/steps/group-by-the-links-bodies.md` section 4: `Session::look` is the one look of every
row's life, a group's joins walked by the link's):

| G4 names | state | |
|---|---|---|
| `KeptWaits` (U4's one reader) | gone with U4's seat (`5428ba6b90`); the read's kept wait is one `KeptWait` of the reader's own | done |
| `poll_groups` outside the work form, `Core::dues`' group arm | compiled in the work form alone (`wz_round`); the direct form reads a group's due off its row with every face's | done |
| the rejoin's time the group row's due | the row's due word holds the join again's time (`face.read.due.set_pump_us(GroupFace::due_us)`) | `a_lost_group_is_joined_again_at_its_rows_due`, no longer ignored, green |
| `turn_rows`' group branch, `group_turn` as a second turn body, `upkeep_group` entered twice by it | gone: one turn body over the row's kind, below | `every_row_a_read_walks_is_turned_by_the_one_row_turn` |
| `read_awaited`'s own lend (`AwaitedReads`, `AwaitedGroup`) | gone: a run of the step's own reads (`StepReads::run`) | below |
| the rejoin the row's life (`FaceRow::life`) | the group row's life is written idle at the join and read by no one | moved to TR6, below |

What G4 does: **one turn body over the row's kind.** A read's walk (`turn_rows`) turns every
row through `face_pass` and `row_turn`, with no branch of its own for a group. `row_turn` is the one
turn: a look, a step, and a second look where the step moved the row, each phase choosing its arm by
the row's kind (`RowKind` in the row's marks):

- the look: a face's is `life_turn` (the life told what the link brings, the session's bookkeeping);
  a group's is the group's upkeep under the session's lock (the end of its last session read, a
  join again whose time came made, the join's session seated in the row with the row's send place
  taken first where the seat changes the send half), then the row's due written (`group_look`). A
  look after a step also asks the members' keyexprs once the join's first JOIN has left, and the
  liveliness tokens a join again owes, so no ask leaves ahead of the JOIN. A look after a step that
  ran on skips the upkeep: `upkeep_group` runs at the first look and after a step that ended the
  session, where an end or a join's time gives it work. A look that finds the session closed leaves the group through its row's place and
  ends the read as a face's look ends it (`SessionClosed`);
- the step: a face's is `pump_turn`; a group's is `step_group`, or the reads in the group's receive
  where the read's wait was left to the group (`StepReads::run`), then the replies owed drained
  (`group_step`); where the session ended, the second look closes its link under the row's place
  and lets its pump go before it reads the end;
- the second look: a face's where its step moved it (its life due, its session established); a
  group's after every step, as the turn before G4 took the session after every step: it reads the
  end of the session the step ended and writes the row's due.

`group_turn` goes, its parts becoming the group's arms of the look and the step; the open's turn of
each group row (`first_group_steps`, which sends the first JOIN before the open returns) turns the
row through `row_turn`. The quiet pass (`look_due`) is a face's alone: a group row is turned whole,
so a pass that turned one is not steady and keeps no wait, as before. Nothing a member's datagram
does changes; the group suites hold it (`tests::group` in both forms, with and without
`multicast-beside-unicast`, and `host_group`). New test:
`every_row_a_read_walks_is_turned_by_the_one_row_turn` (`tests/group.rs`): a read of a member that
dials nothing turns the dial row and the group row through `row_turn`, one turn each, counted by
kind (`Takes::face_turns`, `Takes::group_row_turns`); red if the group row is turned by a body of
its own.

Kept, and why:

- The rule of the reads in a group's receive (a datagram a wait, the read's turn owed ending them)
  is written apart from the engine, in the session core's step (`StepReads::run`), so its scripted
  tests (`group_step.rs`: the deadline, the owed turn, the end, the empty wait) judge the rule
  with no socket. The engine's read is its one reader (`RunReader`, `direct.rs` `GroupHand`).
- The rejoin as the row's life: the life column is `unicast_link`'s machine (`link_life.rs`), whose
  lost link is dialled again at once and whose taken face goes with its link; a group's end is joined
  again `redial_ms` later and the row stays. Bending that chart to a group would put a group's states
  in every link's machine. The owner's TR6 ruling (`transport-l2.md` 6.10: one chart, an instance per
  transport row, the lease rule one state above) gives the group row its own instance of the one
  transport chart, and U5c compiles it; until that pin the rejoin's time is the row's due (above),
  and the group row's life stays written idle and read by no one.

### 5.6 G5 read against the lane tip `a544fb32af`, measured, and its acceptance

Read 2026-12-03 after G4. Every name G5's row deletes is still in the tree: `group_joining`,
`GroupJoining`, `GroupParts`, `GroupSeat`, `JoinSeat`, `seat_group`, `GroupSessionSeed`,
`GroupPlace::build`, the read column's `group: Option<GroupPump>` beside the link's pump,
`FaceCells`, `GroupLabel`, `GroupEnd`, `GroupTurn`. Part of 5.3's split is in: `GroupPump` is a row
part (`GroupRowPart`: the runtime, the clock, the row's due word, the session's place, the row of
the table of groups) and a join part (`GroupJoinPart`: the reads and the records of one join).

Sizes, read by a check-time probe of the closed host links (`PosixLinks::Closed`, `std`, x86_64,
`group,app-transport,listen`) on `a544fb32af`:

| type | bytes |
|---|---:|
| `GroupSlot` (one group's row of the table of groups) | 13,224 |
| of it: the member table (`MemberPlace`) | 9,592 |
| of it: `GroupRow` (transport, transmit state, cells) | 1,544 |
| of it: the join (`GroupFace`) | 1,104 |
| of it: the session's place (`GroupPlace`) | 912 |
| `GroupPump` (the read column's group handles) | 96 |
| `DirectPump` (a link's pump, the read column) | 288 |
| `LinkRx` (a face row's read column) | 824 |
| `DirectFace` (one face row) | 3,360 |

What that changes in G5's row: the session's place by value in the face row's pump column would grow
every face row by 624 B (912 against the link pump's 288), paid by each of `max_faces` rows for a
group only the group's row holds. G5 keeps the session's place in the group's row of the table of
groups, which only a group has, and makes the column the one sum of the link's pump and the group's
handles (`GroupPump`, 96 B), so every face row sheds the `Option<GroupPump>` it carries beside the
link's pump. The same reading keeps the send part a handle
(`a_group_rows_send_part_is_a_handle_on_its_transmit_state`, `direct.rs`). The rest of the row
stands.

G5's steps, each one commit that deletes the old path and keeps every test:

- **G5a, the open in place and the one column, in two commits.** A join is given its row by the
  holder of the group row's read slot and send place, where it lies: at the open by the open,
  which takes each group row's slot before the session's lock, and at a join again by the row's
  look (`group_look`), which holds both. The join's handles are written in the row's pump column,
  whose variant the row's kind selects (`RowKind::Group` from the open on), and the join's
  caller opens its session in the session's place once the stack said it joined
  (`open_group_join`), which opens the link: a join the stack has not answered sends
  nothing. Its send part is placed in the row's send place then; no join leaves anything owed to
  the row. The first commit gives the join its row and deletes `JoinSeat`, `GroupSeat`,
  `GroupFace::seat` and `take_seat` and the `LinkRx` seat; the second sums the column and
  deletes `LinkRx::group` (`a_rows_read_column_holds_a_link_or_a_group_in_one_place`, red if the
  column holds the group's handles beside the link's pump). Tests:
  `a_join_is_built_in_its_row_and_owes_the_row_nothing` (the open's join leaves the row's column
  written and the group's JOIN the first datagram it sends; red if a frame precedes the JOIN, or the
  row is built by a later turn), `a_groups_row_replaces_a_join_in_place_and_closes_a_refused_joins_transport`
  (`place_tests`, the old driver dropped before its transport; kept), and every group suite in both
  forms.
- **G5b, the join's parts made where they lie.** `group_joining`, `GroupJoining`, `GroupParts` and
  `GroupSessionSeed` go: the join reads the config's group and places the transport, the transmit
  state, the cells and the session in their places in one body. `GroupPlace::build` becomes that
  body's write of the session. Test: the open's and a join again's parts are read in place by the
  first step (red if a join builds a value it moves into a place).
- **G5c, the open's adapters.** `FaceCells`, `GroupLabel`, `GroupEnd` and `GroupTurn` fold into the
  group's row and its join: what a member's row is labelled with is read off the config's group by
  its row; the end the read leaves is the session's place's state. Test: `connectivity`'s member
  rows name the group's endpoint as before (red if a member row names none).

The work form (`wz_round`), whose join is a task, keeps its own join through G5; what G5 deletes is
the direct form's.

## 6. What main measures at each tip

- Twin and client totals and areas (the client unchanged to the byte at every step).
- The per-feature row `multicast-transport` of the twin, against the plan's 108,926 of `cd4e64b41a`.
- The receive Ir of a member's Frame (the pico-compare multicast arm): not above G0's at G4 and G6.
- At G2, on the Windows host: arm W's parks and wakes of the read thread per publish, and the
  multicast throughput cell, against the `wmc3` reading.
- RAM: the face row's size at G2 and G5 against the table of groups it replaces (3.3).

## 7. Interlocks

| lane | seam | how this lane takes it |
|---|---|---|
| U1 (`u1-one-session-core.md`) K3, R1, S1, S2 | the face row's columns, the region plan, the one step, a group row stepped by the same look and walk | G1 is K3's kind column for groups; G4 is S2's premise; G5's open is what R1 lays out. U1's S1 moves these rows into the session core afterwards: G1 to G5 change the rows' content, not their owner |
| U3 TL1 (`u3-closed-link-set.md`) | the face row owns its link by value, generational handles | G2's group parts are the group row's link by value; TL1's generation covers them with the link's |
| transport-l2 TR6 | one chart for link, group and member | U5c |
| entity machine E4, E5; one-receive-walk | the one hand-off and sink | G3's telling uses E5's one declare and the face walk; no new sink |
| Windows multicast (`ir-multicast.md` 7.12) | the send under the session's lock | G2 |

## 8. What this note does not claim

- No figure here was measured by this lane; the estimates are from the 11-28 readings named, and the
  merged G0 point has not been read by anyone.
- That 3.3's per-row RAM is acceptable: G2 measures it and chooses between by-value parts and a
  placed handle.
- That a step's wait for its group's place costs the read nothing measurable: an operation's hold
  keeps every place for its length, so a step may wait that long before its replies leave. The
  Windows arm and the receive Ir of a member's Frame read it at G2.
