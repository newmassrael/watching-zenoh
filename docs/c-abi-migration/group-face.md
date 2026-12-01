# A group is a face of the one session: its row, its send place, and its end state (group-face)

Status: design, 2026-11-30, lane grp-face-1130, written on `aaba9523d4` from the lane branches
named in section 4. Plan row A (the group a face of the one session, L3) and U5 (the group to its
end state) of the byte plan for `pico-api-coop-nostd` (the twin) under zenoh-pico's 280,287 B. It
extends `twin-sessions.md` (MC1 to MC8), `group-rows.md` (R1 to R4), `mcast-tx1.md` (F7, the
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

The Windows multicast lane read the cost of the third and fourth rows (`docs/win-budget/ir-multicast.md`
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

### 3.1 The send place holds the group's transmit state

The row's send place is the group transport's transmit lock, as zenoh-pico's `_mutex_tx` is. The
parts the place holds are, where `group` is built, a variant per kind (`RowParts::Link(Wire)`,
`RowParts::Group(GroupParts)`); `GroupParts` holds `GroupTxCore` and the link cell by value, so the
only way to the group's transmit state is a hold of the place (`FaceSite::hold_send`, `lend`,
`try_lend`). No pointer handle on the stage (`GroupTxStage::at`), no `Rc` pace and no `GroupRow`
place is left for a path to reach it by, which is what makes the move total rather than a lock some
path may miss: a path that does not hold the place does not compile. Each path then holds:

| path | today | after | lock order |
|---|---|---|---|
| a publish's group leg | every group under the deciding take of the session (`put_on_groups`) | the row's leg as a face's: `Held::Alone` on the group row, the session let go of first (`put_leg`'s path); `put_on_groups`, `publish_to_groups` and `GROUPS_LEG` go | send place alone |
| an operation (announce, retract, a filter's Interest, an ask) | the group's leg under the session's lock | the operation's hold of every face's place (`FacesMark`, `Held::Every`) takes the group row's too, before the session's lock; a send to a row the hold does not keep is a try (`send_through`) | send places, then the session |
| a reply the step answers a member with (a query's reply, an Interest's declarations, a keyexpr ask's answer) | the stage, at once, under the session's lock | written into the row's reply queue (read half, the `MAX_MULTICAST_REPLIES` quota it has today) under the session's lock; the step, with the session let go of and no hand-out running, waits for the row's place and writes the queue out, at each frame's end (the drain MC5d moved there) and before its read slot is let go of. A reply is never dropped because its group's place is contended; one past the quota is dropped and counted, as today | read slot, then send place (waited for) |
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

A row's send parts are as large as their largest kind where `group` is built, as zenoh-pico's
transport union is. The group's parts move out of the arena's table of groups (`lay_group_rows`, a
row per config group) into the face rows; where `MAX_FACES` rows each grow to the group variant, the
table of groups' bytes go and every face row grows by the difference between the group parts and a
`Wire`. That difference is stated per row at G2 by `size_of` (a const assertion of the row's size
in the region plan's test). G2 keeps the form whose face row times row count is the smaller
(the coordinator's ruling of 2026-11-30): the group parts by value in every row's send place, or a
handle there (`PlacedRef`, P3) on parts laid once per group, which only the place's holder
dereferences; the commit states both products and which it kept.

The table of groups is the face table's subtype table, and it stays. The face table holds what
every face has (its kind, its read slot, its send place, its texts); the table of groups holds what
a group alone has (its join, its member table), one row per config group, reached from the group's
face row by one handle column and by nothing else. A face record does not carry a group's columns,
which every row would then pay for whatever its kind. What a group's row holds today that every
face has (the session's place, the send parts, the reply queue) leaves it for the face row's own
halves at G2, G4, G5 and G7; the join and the member table stay in it.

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
| **G2** | the send place holds the group's transmit parts (3.1); counters as lock-kind words | `put_on_groups`, `publish_to_groups`, `GROUPS_LEG` and its holder mark, `batch_groups`, `GroupTxStage`'s pointer handle, `GroupRow`'s transmit and link places, the `Rc` pace | G1 | -1,500 to -4,000 (the groups' legs 2,846 read at 11-28, the batch and mark arms; less a variant arm in the face leg) | a group's publish leg finds the session's lock free inside the transport's send (a transport double that tries the lock in `try_send_to_group`; red if the leg is sent under the session); a reply the step answers while another thread holds the row's place leaves once that thread lets go, with no drop counted (red if it is dropped, or written with the session held); one past the quota is dropped and counted once; an operation's hold keeps the group row's place (red if `wire_for` of the hold's mark answers none for it) |
| **G3** | one telling and one drain (MC6, B4): a declaration's, a retraction's, a filter's and an ask's legs walk the face rows and reach a group row through its place; a member's asks drained by the face's drain into the face's sink | the group legs of each operation (`ask_groups_for_keyexprs`, `ask_group_for_keyexprs`, `send_join_on_groups`'s walk, the groups' arms of declare, retract and filter), `GroupKeyexprAnswers`' own drain, `MulticastReplySink`'s second drain instance | G2 | -2,000 to -4,000 (P5 10,830 at 11-28, less what the lane tip took: the entity's and filter's group lists) | a declaration reaches a face and a group by one walk (one send each, counted; red if the group is told by a second walk or twice); a member's ask is answered through the face's drain (red if the answer bypasses the row's place) |
| **G4** | one wait and one read (MC7, B3): the row's turn is one body over the kind; the group's step the row's pump column; the rejoin the row's life (a lost group's due) | `group_turn`, `step_group`, `DirectSlot`'s group column beside the pump, `poll_groups`, `upkeep_group`, `read_awaited`, `GroupPump`'s own lend | G1 | -2,500 to -5,000 (P4 12,287 at 11-28, less the win-mc and base reads that took the group's own walk) | `a_quiet_read_reads_a_face_and_a_group_in_one_run` (`tests/host_group.rs`) by the one turn; a lost group is rejoined at its row's due by the turn that reads it (red if the rejoin waits for another walk) |
| **G5** | the open in place (MC8, B5): a join is the row's open, the link the stack's typed group (U3), the parts placed in the send place, the step in the read slot, the first JOIN sent; a rejoin replaces them in place | `group_joining`, `GroupJoining`, `GroupParts`, `GroupSeat`, `seat_group`, `GroupPlace::build`, the table of groups' columns of what every face has (the session's place, the send parts; the replies are G7's); the open's adapters of 5.2 (`GroupSessionSeed`, `FaceCells`, `GroupLabel`, `GroupEnd`, `GroupTurn`) | G2, G4 | -7,500 to -14,500 (P1 24,822 and P8 9,191 at 11-28 against 5,970, less U3 G1 and G2's 1,739; and the open's share of 5.2's adapters) | a join places the row's parts where they lie and its JOIN leaves before any frame (red if a frame precedes it); a rejoin drops the old driver before its transport (the lane tip's `place` test, moved); the region plan lays the table of groups with the join and the member table alone |
| **G6** | one frame admit over `PeerRx` (TR3's group side, B2's rest): a link's and a member's frame and fragment gated by one body | `ingest_frame_by_src_qos`'s and `ingest_fragment_by_src_qos`'s gates beside `admit_head_in_place` | none (session core) | -800 to -1,500 (TR3's estimate) | the same SN sequences give a link's and a member's `PeerRx` the same verdicts (table-driven; red if either arm judges a stale, a gap or a wrap otherwise) |
| **G7** | a group's replies take the link's writer and its wait rule (5.2, R1): a reply the step answers is written by the face's writer under the row's send place, and one the place cannot take now waits as a link's write waits | `MulticastReplySink`, `MulticastReply`, `MulticastReplyEnqueue`, `ReplyTable`, `ReplySlots`, `RowReplies`, `owe_final`, `drain_group_replies` (what G3 leaves of them), and the out-of-line reply encoder kept as interim (`RowReplies::enqueue_reply`) | G2, G4 (the lock order: the row's send place before the session's lock, which G2 makes the place and G4 the one turn) | -4,500 to -6,000 (about 6,400 B of the bodies named, main's reading of 12-01) | a reply the step answers while another thread holds the row's place leaves through the face's writer once that thread lets go (red if it is kept in a table of the group's own, or written with the session held); a reply the place cannot take waits as a link's write waits and is counted as one (red if the group drops or queues it by a rule of its own) |

Order: G0, G1, then G2 and G4 (independent, both on G1), G3 on G2, G5 on G2 and G4, G7 on G2 and G4. G6 touches only
the session core and may land at any point. Sum of the ranges: -19,300 to -37,000 on the twin from
the merged G0 point; the plan's A row (-47,300) was priced from `1a462b7ffa`, before MC5c seam 3, the
one fragment stage, TR1, TR2 and the lane tip's rows landed, so main's reading at G0 says how much of
A is left for G1 to G6.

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
