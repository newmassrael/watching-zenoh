# A group is a face, not a second session beside the faces (group-one-face)

Status: design, 2026-12-17, lane `l3-group`, on main `02113e1a2d`; carried and read whole again
2026-12-18 by lane `group-one` (section 0). A structural size lane (owner
ruling 2026-11-29; the L3 ruling of 2026-12-15, sessions first): this note fixes, before any code,
the steps that take the group's own session plumbing out of the engine and what each deletes. It
continues `group-face-kind.md` (GK and GKN steps) and `docs/c-abi-migration/group-face.md`, and
applies `docs/c-abi-architecture.md` P1 (one fact, one owner) and P5 (static composition).
Nothing here was built or measured by this lane: section 1's figures are the size ledger's explain
report of `pico-api-coop-nostd` (2026-12-17), section 2's whole symbols of the size verdict's
receipts of `80538a862c` (images `pdef`, `api`, `ship`), and every estimate states its basis.

## 0. The replacement read whole again (2026-12-18)

Read again by lane `group-one`, which carries this lane's chain from `group-g0f5-1217`
(G0-d to G0-f5, walk 2 of G0-o and the three switches of section 5), on main `f007cdd60b`.
The figures are the size ledger's `--explain --lines` of `pico-api-coop-nostd` at that commit
(zenoh-pico `6a881c21dad1`), each body's bytes the job `multicast` places
(`deploy/size_ledger.json`, `jobs`: the wz owners `multicast|group|::join|member|...`, the
zenoh-pico files `transport/multicast`, `link/multicast`, `udp_multicast`). The job reads wz
31,227 B against zenoh-pico 9,470 (3.30); the bodies below hold 27,755 and 9,170 of it. The
other cases hold no group: `pico-client-coop-nostd` 0 B and `pico-peer-coop` 271 B of the job on
the wz side, zenoh-pico's builds of them 45 B each, so the cell is `api`'s (and `pdef`'s and
`ship`'s, read by the verdict).

### 0.1 zenoh-pico, by job, file and lines

| job | body | B | file:lines |
|---|---|---:|---|
| receive | `_z_multicast_handle_transport_message` | 2,580 | `src/transport/multicast/rx.c`:122-546 |
| receive | `_zp_multicast_lease_task_fn` | 303 | `src/transport/multicast/lease.c`:88-160 |
| receive | `_z_read_udp_multicast` | 297 | `src/link/transport/udp/udp_multicast_posix.c`:328-374 |
| receive | `_zp_multicast_process_messages` | 227 | `src/transport/multicast/read.c`:31-65 |
| receive | `_z_multicast_recv_zbuf` | 205 | `src/transport/multicast/rx.c`:38-85 |
| receive | the read task, its failure, the buffer and the rest (11 bodies) | 815 | `read.c`, `lease.c`, `rx.c`, `udp.c` |
| open | `_z_listen_udp_multicast` | 1,386 | `udp_multicast_posix.c`:163-288 |
| open | `_z_multicast_transport_create` | 540 | `src/transport/multicast/transport.c`:32-114 |
| open | `_z_open_udp_multicast` | 538 | `udp_multicast_posix.c`:74-160 |
| open | `_z_multicast_open_peer` | 409 | `transport.c`:117-151 |
| open | `_z_new_link_udp_multicast` | 333 | `src/link/multicast/udp.c`:109-133 |
| open | `_z_close_udp_multicast` | 239 | `udp_multicast_posix.c`:291-325 |
| open | the endpoint's keys, info, zid and wrappers (16 bodies) | 554 | `udp.c`, `multicast.c`, `transport.c` |
| tx | `_zp_multicast_send_join`, the keep-alive and JOIN tasks, the close and the writes (9 bodies) | 744 | `lease.c`:31-199, `transport.c`:164-171, `udp.c` |
| | the job | 9,170 | |

What makes it small is one structure: the group is a transport kind (`_z_transport_t` holds a
unicast or a multicast transport over one `_common`) under the one session. Its members are a
list in the transport (`_peers`), each a peer the session's one handler reads
(`_z_handle_network_message(&ztm->_common, msg, &entry->common)`, `rx.c`:225), so a member's
frames, declarations and queries go through what a unicast peer's go through. What the session
sends on the group is written by the session's one sender of each message
(`_z_send_n_msg` over the transport's `_send_f`), so the group is told nothing of its own. Its
duties are three task functions of the transport (read, lease with the keep-alive, JOIN).

### 0.2 wz, by the same jobs

| job | wz | zenoh-pico | the largest bodies (B of the job) |
|---|---:|---:|---|
| open | 8,276 | 3,999 | `TransportState::open_group` 4,113, `GroupFaces::join_group` 1,477, `parse_group_locator` 1,105, `MulticastSocket::drop_sent_by` 605, `leaving_by` 229, `settle_groups` 225, `keep_in` 169 |
| receive | 6,606 | 4,427 | `StepReads::take` 3,307, `meet_join_seated` 618, `StepReads as FaceRx::begin` 540, `find_by_src` 412, `HostGroupReceive::read_socket` 344, `StepReads as FaceRx::serve` 301, `JoinIn::read_into` 205, `perform_link_duties` 200, `depart` 180 |
| choreography | 7,027 | 0 | `Session::group_step` 1,427, `GroupRow::place` 846, `Session::group_life` 786, `GroupPump::seat` 776, `Telling::read_row` 774, the group arms of `link_wait` 289, `look` 230 and `look_input` 141, `leave_group` 244, `GroupTable::over` 230, `GroupStep::stop` 222, `GroupFace::due_us` 168 |
| told | 4,744 | 0 | `tell_group` 1,109, `DirectSink::retract_member` 534, `StageReplies::offer` 522, `MulticastReplySink::send_reply_parts` 386, the group arm of `get_on` 345, `GroupTx::publish` 292, `GroupDeclare::parts` 248, `next_group_member` 228, `multicast_tx_declaration` 226, `tell_member` 211 |
| tx | 1,102 | 744 | `GroupTxCore::join_at_once` 489, `push_riding` 200, `TxWire::offer` 194 |
| | 27,755 | 9,170 | |

The bodies' lines: `open_group` is `wz-runtime-posix/src/multicast.rs`:212-2076 (3,114) and
`wz-capi-coop/src/host_group.rs`:74-164 (372); `StepReads::take` is
`wz-session-core/src/multicast_rx.rs`:107-1585 (1,536) and `multicast_dispatch.rs`:1729-3661
(774); `join_group` and the choreography are `wz-capi-coop/src/engine/group.rs`; `tell_group`
is `group.rs` (642) and `multicast_tx.rs`:67-526 (271).

### 0.3 Why wz does the same work in more bytes

Four causes, each a second copy of something the session has once, and one of generality:

1. A second session's life (choreography, 7,027 B, none in zenoh-pico). The group's row keeps a
   driver of its own beside the row's: its pump is seated, placed, stepped, stopped and left by
   bodies of its own (`GroupPump::seat`, `GroupRow::place`, `Session::group_step`,
   `group_life`, `GroupStep::stop`, `leave_group`), its due is its own word
   (`GroupFace::due_us`), and every walk of the faces (`look`, `link_wait`, `get_on`,
   `put_on_faces`) carries an arm for it. zenoh-pico has three task functions of the transport.
2. A second receive walk (receive, +2,179 over zenoh-pico). A member's frames are walked by the
   group's own walker (`multicast_rx`: `member_frame_in_place`, `lend_member_records`, the
   step's `StepReads`), beside the unicast walk of a link's frames, and a member is found and
   left by a table of its own (`MulticastDispatcher`'s `PeerSlot`s, `find_by_src`,
   `depart`, `session_duties`) beside the face table. zenoh-pico finds the member by a loop
   over `_peers` (`rx.c`:161-176) and hands its frames to the one handler.
3. A second writer (told, 4,744 B, none in zenoh-pico). What the session tells the group is
   written by the group's own writer of each message (`tell_group`, `GroupDeclare`,
   `multicast_tx_*`, `StageReplies`, `MulticastReplySink`) around the encoder the link's
   writers share. zenoh-pico writes it with `_z_send_n_msg`.
4. A general open where zenoh-pico's is one path (open, +4,277). The open resolves a plan of
   the link's keys for every kind of socket (`LinkPlan`), keeps a table of ports, filters the
   member's own datagrams in the kernel and sets the loopback policy, reads the group's endpoint
   with a key walk of its own (`parse_group_locator`), and makes the group's parameters again at
   each join (`join_group`). zenoh-pico opens two sockets in two bodies and makes the transport
   once. The three bodies with no counterpart are switched off in the zenoh-pico preset (section
   5) and walk 2 lays the two sockets from one plan; both are on this lane's chain.

### 0.4 The target: a group is a transport kind of the face row

One shape, zenoh-pico's, written in wz's terms: the face row's link is a stream link or a group;
everything above the link is the row's.

| job | what it becomes | goes | target (B) |
|---|---|---|---:|
| choreography | the group's duties (its JOIN beacon, the members' lease, its stop) are the row's tick duties, as a link's keep-alive and lease are; its step is the row's receive turn; the faces' walks hold no group arm | every body of the choreography row of 0.2 (G0-e, G0-f, finished) | 0 |
| receive | one handler of a transport message read from a datagram with its source, as `_z_multicast_handle_transport_message`: the member found by a loop over the group's member array, the JOIN, KeepAlive, Close, Frame and Fragment arms, a member's frames handed to the row's one record walk with the member as the peer | `StepReads` (`take`, `begin`, `serve`), the group's record walk (`member_frame_in_place`, `lend_member_records`), `MulticastDispatcher`'s named bodies and `PeerSlot::leave` (G0-g, widened to the walk), `perform_link_duties`' group copy | 4,900 |
| told | the link's writers of each kind over the face's push (G0-L); a member's replies written by the face's `ResponseSink`; the group's policy a face fact | `tell_group`, `GroupDeclare::parts`, `multicast_tx_declaration`, `GroupTx::publish`, `StageReplies::offer`, `MulticastReplySink`, `retract_member`, the group arm of `get_on` | 600 |
| open | G0-o, its three walks (section 2.4) | as section 2.4 | 4,500 |
| tx | the group's transmit state, its JOIN and keep-alive (`GroupTxCore`) | nothing | 900 |
| | | about 16,900 | 10,900 |

The replacement is complete at 10,900 B or less of the job (zenoh-pico 9,470, 1.15), every body of
0.2's "goes" deleted and none standing beside what replaced it, and no image's RAM grown. Against
section 1.3's target (17,776 of the cell) it adds the receive's walk and the told job's replies:
section 1.2 kept `StepReads::take` and the member's replies as the group's own work, and 0.3
cause 2 and 3 read them as second copies of the row's.

### 0.5 The proof before the steps

The steps since G0-d measured -128, +0 and +368 in `api` (G0-d, G0-e, G0-f1), each adding
the group as an arm to the row's paths while the group's own path still stood.

Read again at `dbe6b92fda` (the size ledger's `--explain --lines` of `pico-api-coop-nostd`), the
job reads 30,278 B. The receive is already one handler: `StepReads::take` (4,937 B whole, 3,274 of
the job) is `GroupStep::read_one` (`wz-session-core/src/group_step.rs`), one receive around the
group's walk, zenoh-pico's `_z_multicast_recv_zbuf` and `_z_multicast_handle_transport_message`
in one. A probe of a new handler would measure that body again, so the probe measures the
choreography instead (cause 1 of 0.3): the group's step made of the row's receive, its reads made
anew for each call of it (`GroupPump::reads` with the calls `Begin`, `TakeHeld`, `Serve` and
`End`), and the hold of the row's send place lent through the row's walk to the step's begin
(`HeldLend`, `lend_held`, `take_lent`, `end_lend`).

| probe | what it held | `api` against `dbe6b92fda` |
|---|---|---:|
| 1 | the target, one walk of the group's own reads made once with the hold handed to them, kept beside today's path by a black-boxed branch | +1,761 |
| 2 | the target alone: the row's receive a link's, the eight group arms of `LinkRx`'s receive, the lend and the four call shims deleted | -480 |

(new - deleted) is -480 B in `api`, text alone, RAM 0. A group's row loses the lend's word, 8 B
(`GroupPump::lent`); the hold is a value of the step's walk (`RowSends`, on the stack) and the
seat is unchanged. The probe passed: G0-f6 is the step (section 2.6), and G0-g and G0-L follow.

### 0.6 OL-6c, the group's session counted in the transport: the proof

OL-6c (`docs/size/win-design/sessions-one-layer.md` section 4, S4) is a place: it moves the
group's session out of the `sessions` area into `transport`, where zenoh-pico counts its
multicast transport (`src/transport`), and changes no image. Read on the size ledger's
`--explain` of `pico-api-coop-nostd` at `7fa31a59d7` (2026-12-18, zenoh-pico `6a881c21dad1`),
each byte by its source owner, what of the group is still in `sessions`:

| part | wz owners | B in `sessions` | moved by |
|---|---|---:|---|
| the member table and its rows, the group's and each member's machine, the step, each member's declarations | `multicast_dispatch`, `multicast_peer_rows`, `group_step`, `multicast_peer`, `session_fsm_multicast`, `member_row`, `multicast_member_scope` | 0 (5,255 at `a73668e755`) | the ledger's rules, `a73668e755` |
| the engine's group | `wz_capi_coop::engine::group`, `engine::direct` | 0 | the ledger's rules (both `transport`) |
| a member's departure, the JOIN's parameters, the hold of the member table's lock | `multicast_peer_lost` 533, `multicast_params` 199, `group_hold` 55 | 787 | OL-6c's one step: three owner rules of `deploy/size_ledger.json` |
| the group's endpoint text | `group_locator` | 1,412 | not OL-6c: zenoh-pico reads it in `src/link` (`driver`); it is WS-2a's one locator reader and G0-o's `parse_group_locator` |
| a group's replies | `multicast_reply_sink` | 544 | not OL-6c: zenoh-pico builds a reply in `src/net` (`sessions`); a second writer, G0-L's |
| the engine's group lookups and tells | `next_group_member`, `group_at_mut`, `replay::tell_groups_declared`, `filter_scope::group` | 41 | not OL-6c: session work, G0-L's |
| the scout's group address | `scouting_host::parse_multicast_locator` | 66 | WS-3 |
| | | 2,850 | |

The three that move are transport work in zenoh-pico: a member's departure is the lease task's
(`src/transport/multicast/lease.c` @ `_z_transport_peer_multicast_slist_extract_all_filter`), the
JOIN's parameters the transport's
(`include/zenoh-pico/transport/transport.h` @ `} _z_transport_multicast_establish_param_t;`),
and the member table's lock the transport's (`src/transport/multicast/rx.c` @
`_z_transport_peer_mutex_lock(&ztm->_common);`).

| OL-6c | `api` `sessions` | `api` `transport` | every image |
|---|---:|---:|---:|
| done (`a73668e755`) | -5,255 | +5,255 | 0 |
| the step (three rules) | -787 | +787 | 0 |
| the replacement complete | -6,042 | +6,042 | 0 |

It is inside the register's 6,000 to 7,600. `pico-peer-coop` places no byte of the three owners at
the same commit, and `pico-client-coop-nostd` holds no group (section 0): 0 in both. The step's
rules move a case's readings between two areas, so they are filed with the ledger's rebased
rows of the four cases, read by one build on both boundaries (the ledger's `transition`).

**What OL-6c cannot move.** By symbol, the bodies named for the group hold 9,931 B of `sessions`
at the same reading; about 7,100 of it are lines of the session's shared modules inlined into
them: `StepReads::take` 1,131 (`unit_walk`, `face_rejoin`, `lease`, `peer_rx`),
`tell_groups_declared` 1,110 (the told sets), `settle_groups` 1,095 (`face_read`,
`runtime_cell`), `group_life` 682 and `step_group` 443 (`send_place`, `due_word`,
`face_plane`). A rule by owner cannot move them, and neither can a crate move of the group's
modules: the lines are the shared modules'. They leave the area only when G0's steps delete the
bodies that inline them.

**What the move is accepted by.** Section 6 of the one-layer design accepts a move only where the
moved code stays at or under zenoh-pico's same job. The job `multicast` counts by owner name in
whichever area, so OL-6c changes it by 0: 29,505 B against zenoh-pico's 9,470 at this reading.
The move is accepted when the job reaches its bound, which is OL-8c.

**OL-8c on the job.** OL-8c's budget (9,779 to 9,798) is the `sessions` area's GROUP (15,873 at
the 2026-12-15 pin) less its bound. Once OL-6c is done the area holds no group module, and that
measure reads only the shared lines above. The job reads the group whole, so OL-8c is the job
`multicast` to 1.13 times zenoh-pico's, 10,701 B (the ledger's target 10,626), from 29,505:
18,804 B owed. G0's rows are its steps (section 0.4's target, 10,900). Its table is the next
read of this note: each G0 row's cover by body against zenoh-pico's body, and what is left past
them.

### 0.7 OL-8c, the job to its bound: what each G0 row covers

OL-8c (`docs/size/win-design/sessions-one-layer.md` section 4) is the job `multicast` brought to
1.13 times zenoh-pico's, 10,701 B (the ledger's target 10,626), from 29,505 at `7fa31a59d7`:
18,804 B owed. The steps are G0's rows. The table puts each job of section 0.2 against its target
in section 0.4 and the rows on record against what each job has to lose. The job's bytes are
section 0.2's reading (`f007cdd60b`, 31,227 B). The job has lost 1,722 B since then, and the
line read of each body at main replaces that column before a row is restated.

| job | wz (0.2) | zenoh-pico (0.1) | target (0.4) | to lose | rows on record (estimate, or measured in `api`) | left past the rows |
|---|---:|---:|---:|---:|---|---:|
| choreography | 7,027 | 0 | 0 | 7,027 | landed: G0-d -128, G0-e +0, G0-f1 +368, G0-f6 -480; open: G0-f 2,000 to 3,000, G0-lt 300 to 700 | 3,087 to 4,487 |
| receive | 6,606 | 4,427 | 4,900 | 1,706 | G0-g 600 to 1,100 | 606 to 1,106 |
| told | 4,744 | 0 | 600 | 4,144 | G0-L 500 to 1,000 | 3,144 to 3,644 |
| open | 8,276 | 3,999 | 4,500 | 3,776 | landed: G0-o2, G0-o3 (walks 2 and 3); open: G0-o, probes (a), (c) and (d) about 1,677, (b) at most 1,048 (section 2.4.2) | 1,051 to 2,099 |
| tx | 1,102 | 744 | 900 | 202 | none | 202 |
| the job's bytes in no body above | 3,472 | 300 | 300 | 3,172 | none | 3,172 |
| | 31,227 | 9,470 | 11,200 | 20,027 | | 11,262 to 14,710 |

The 11,200 B target already sits above the bound (10,701) by 499. Section 0.4 counted only the
five jobs' bodies (27,755 B) and left out the job's other 3,472. The table finds four gaps:

1. **The choreography goes whole, and its rows cover half of it.** G0-f's estimate (2,000 to
   3,000) counts the bodies it names (`Session::group_step`, `step_group`,
   `perform_link_duties`, `GroupFace::due_us`). The rest of the choreography has no row:
   `group_life` 786, `GroupPump::seat` 776, `Telling::read_row`'s group arm, the group arms of
   `look`, `look_input` and `link_wait` 660, `leave_group` 244 and its row bodies
   (`leave_group_rows`, `leave_group_row`, `let_group_go`), and `GroupTable::over` 230. That
   rest is G0-f's by its own target ("the faces' walks hold no group arm"), so G0-f is restated
   to the whole job, about 6,800 B.
2. **The look's group arms are G0-f's, though G0-e's row names them.** G0-e's row lists
   `Session::group_after` and `Session::group_last` among what it deletes. They stand at
   `12a568595d`, but they are no old path beside a new one: they are the look's two group arms
   (`direct.rs`, the look's one caller of each), the choreography the step as landed
   (`4bb84b141b`, the send part placed under the session's lock) did not take. They go with
   the rest of the choreography in G0-f. The other two bodies the landed rows name are done.
   `Groups::make_group_face` (G0-d) is now the call of the one face maker (`take_row`,
   `link_tables`), and `GroupPlace::stop` (G0-f1) is gone: what stands is `GroupFace::stop`,
   the cell the step's begin reads.
3. **G0-L kept its first estimate when three rows were folded into it.** G0-a, G0-b and G0-c
   (3,600 to 4,900 together) went into G0-L, whose estimate stayed at 500 to 1,000. The told job
   loses 4,144 under its target. Its bodies are `tell_group`, `Replays::tell_groups_declared`,
   `DirectSink::retract_member`, `StageReplies::offer`, `MulticastReplySink`,
   `GroupTx::publish`, `GroupDeclare::parts`, `next_group_member`,
   `multicast_tx_declaration`, `tell_member` and the group arm of `get_on`, each a second
   writer of what `_z_send_n_msg` writes once. G0-L is restated to 3,600 to 4,100.
4. **3,472 B of the job are in no row.** They are the job's lines inside bodies that 0.2 did not
   name (zenoh-pico's are 300). The line read names them. Each goes to the row whose body
   inlines it, or to a row of its own.

With the rows restated (G0-f to the whole choreography, G0-L to the told job, the open to its
probes, and the rest named), the job lands at about 11,200 B. Getting from there to the bound,
499 B, is the receive's: the handler's target of 4,900 against zenoh-pico's 4,427 is the one
target above zenoh-pico's own body.

OL-8c then deletes no body of its own. Its row is folded into G0-f, G0-g, G0-L, G0-lt and G0-o,
and into G0-r, the row of the rest until its read moves each line to the row that inlines it. It is the measure they are judged by: the job `multicast`
at 10,701 B or less in `api`, every body of the "goes" column of 0.4 gone with none standing
beside what replaced it, and no image's RAM grown.

## 1. The cell this replacement is judged by

The cell is the register's: case `pico-api-coop-nostd`, family `multicast`
(`deploy/size_register.toml`), its three areas `sessions`, `transport` and `driver` summed. A
body is the family's on either side by the family's own patterns, read off the body's name (wz:
`group`, `multicast`, `Multicast`, `GroupStep`, `join_group`, `leave_group`, ...; zenoh-pico:
`multicast`, `_z_join`), so the rule is like for like: what zenoh-pico does in a body of its
unicast or of its session (its common `tx.c`, `_z_handle_network_message`, the unicast lease) is
counted in that family on both sides, and the join's codec is in the `codec` area on both sides.
Read from the size ledger's explain report of `pico-api-coop-nostd` of 2026-12-17 (pin
`6a881c21dad1`); the zenoh-pico side is the register's reading of 2026-12-15 to the byte.

| | wz | zenoh-pico |
|---|---:|---:|
| the cell | 36,406 | 11,620 |

By job, each body given to one (a body split over areas summed):

| job | wz | zenoh-pico |
|---|---:|---:|
| choreography | 9,111 | 0 |
| receive | 8,213 | 5,841 |
| told | 4,878 | 108 |
| tx | 1,622 | 1,161 |
| open | 12,582 | 4,510 |

The choreography, 9,111 B, has no counterpart at all: zenoh-pico's group is a
`_z_transport_multicast_t` the one session holds, its network messages handed to the session's
one handler and its sends written by the session's one writer of each message over the
transport's `_send_f`, and its tasks (read, lease, JOIN) are counted with their jobs. wz's group
is a row of the one face table, but beside every link's path it keeps a path of its own: its
step, its seat and placing, its writer of a change. While those stay, the area loses whatever
the rest does, so they are the head of the work (G0).

### 1.1 zenoh-pico, body by body

| job | body | bytes |
|---|---|---:|
| receive | `_z_multicast_handle_transport_message` | 2,976 |
| receive | `_zp_multicast_lease_task_fn` | 665 |
| receive | `_z_read_udp_multicast` | 353 |
| receive | `_zp_multicast_failed_result` | 285 |
| receive | `_zp_multicast_process_messages` | 280 |
| receive | `_zp_multicast_read` | 207 |
| receive | `_z_multicast_recv_zbuf` | 205 |
| receive | `_zp_multicast_read_task_fn` | 197 |
| receive | `_z_multicast_update_rx_buffer` | 177 |
| receive | `_z_multicast_recv_t_msg` | 154 |
| receive | `_z_read_exact_udp_multicast` | 127 |
| receive | `_z_transport_peer_multicast_copy` | 99 |
| receive | `_z_f_link_read_exact_udp_multicast` | 25 |
| receive | `_z_f_link_read_udp_multicast` | 25 |
| receive | `_z_transport_peer_multicast_clear` | 17 |
| receive | `_zp_multicast_peer_is_expired` | 12 |
| receive | `_z_transport_peer_multicast_size` | 10 |
| receive | `_z_transport_peer_multicast_eq` | 9 |
| receive | `_z_udp_multicast_read` | 9 |
| receive | `_z_udp_multicast_read_exact` | 9 |
| tx | `_zp_multicast_keep_alive_task_fn` | 365 |
| tx | `_zp_multicast_send_join` | 276 |
| tx | `_zp_multicast_send_join_task_fn` | 245 |
| tx | `_z_multicast_send_close` | 111 |
| tx | `_zp_multicast_send_keep_alive` | 92 |
| tx | `_z_f_link_write_all_udp_multicast` | 22 |
| tx | `_z_f_link_write_udp_multicast` | 22 |
| tx | `_z_send_udp_multicast` | 19 |
| tx | `_z_udp_multicast_write` | 9 |
| told | `_ze_admin_space_query_handle_pico_transport_0_multicast_peers` | 86 |
| told | `_ze_admin_space_encode_multicast_peers` | 22 |
| open | `_z_listen_udp_multicast` | 1,454 |
| open | `_z_multicast_transport_create` | 593 |
| open | `_z_open_udp_multicast` | 575 |
| open | `_z_multicast_open_peer` | 438 |
| open | `_z_new_link_udp_multicast` | 337 |
| open | `_z_close_udp_multicast` | 288 |
| open | `_z_f_link_listen_udp_multicast` | 134 |
| open | `_zp_multicast_fetch_zid` | 129 |
| open | `_zp_multicast_info_session` | 129 |
| open | `_z_endpoint_udp_multicast_valid` | 123 |
| open | `_z_f_link_open_udp_multicast` | 123 |
| open | `_z_multicast_transport_clear` | 37 |
| open | `_z_f_link_close_udp_multicast` | 37 |
| open | `_z_f_link_free_udp_multicast` | 33 |
| open | `_z_multicast_transport_close` | 15 |
| open | `_z_multicast_open_client` | 10 |
| open | `_z_get_link_mtu_udp_multicast` | 10 |
| open | `_z_udp_multicast_close` | 9 |
| open | `_z_udp_multicast_endpoint_clear` | 9 |
| open | `_z_udp_multicast_endpoint_init_from_address` | 9 |
| open | `_z_udp_multicast_listen` | 9 |
| open | `_z_udp_multicast_open` | 9 |

### 1.2 wz, body by body, with the step that deletes it

A body under "stays" is the group's own work that zenoh-pico does too (its receive, its member
reports, its transmit below the seam of section 2.1) and that no step of this note deletes.

| step | job | body | bytes |
|---|---|---|---:|
| G0-e | choreography | `engine::group::LendTx::new::call` | 1,549 |
| G0-e | choreography | `engine::group::GroupPump::seat` | 1,005 |
| G0-e | choreography | `engine::group::GroupRow::place` | 884 |
| G0-e | choreography | `engine::direct::DirectFace as engine::group::GroupRowPlace::hold_tx` | 120 |
| G0-e | choreography | `engine::direct::DirectFace as engine::group::GroupRowPlace::try_tx` | 103 |
| G0-f | choreography | `engine::Session::group_step` | 4,094 |
| G0-f | choreography | `engine::direct::LinkRx::leave_group` | 328 |
| G0-f | choreography | `engine::group::GroupFace::due_us` | 289 |
| G0-f | receive | `group_step::GroupStep::stop` | 235 |
| G0-f | receive | `group_step::perform_link_duties` | 230 |
| G0-f | choreography | `engine::group::GroupPlace::stop` | 180 |
| G0-f | choreography | `engine::group::ClockPace as engine::group::Pace::wait_room` | 48 |
| G0-f | choreography | `engine::group::ClockPace as engine::group::Pace::now_us` | 5 |
| G0-f | choreography | `engine::group::ClockPace as engine::group::Pace::pass` | 1 |
| G0-g | receive | `multicast_dispatch::MulticastDispatcher::find_by_src` | 447 |
| G0-g | receive | `multicast_dispatch::MulticastDispatcher::depart` | 227 |
| G0-g | receive | `multicast_dispatch::PeerSlot::leave` | 169 |
| G0-g | receive | `multicast_dispatch::MulticastDispatcher::session_duties` | 125 |
| G0-g | receive | `multicast_dispatch::MulticastDispatcher::peer_zid` | 32 |
| G0-L | told | `engine::group::tell_group` | 1,079 |
| G0-L | told | `multicast_tx::multicast_tx_declaration` | 408 |
| G0-L | told | `engine::group::GroupTx::publish` | 394 |
| G0-L | told | `multicast_tx::multicast_tx_publication::{closure#0} as tx_buf::encode::WireWrite::write_wire` | 45 |
| G0-L | told | `engine::group::GroupTx as engine::group::GroupPush::answer` | 43 |
| G0-L | told | `engine::group::GroupTx as engine::group::GroupPush::push` | 8 |
| G0-o | open | `transport::state::TransportState::open_group` | 5,055 |
| G0-o | open | `engine::Session::settle_groups` | 2,746 |
| G0-o | open | `session_state::SessionState as engine::group::GroupFaces::join_group` | 1,632 |
| G0-o | open | `group_locator::parse_group_locator` | 1,359 |
| G0-o | open | `net::PosixUdpSocket as group::MulticastSocket::drop_sent_by` | 645 |
| G0-o | open | `engine::open::OpenHold::group_table` | 298 |
| G0-o | open | `multicast::leaving_by` | 285 |
| G0-o | open | `group_transport::keep_in` | 179 |
| G0-o | open | `multicast::HostGroupTransport as group_transport::GroupTransport::close` | 102 |
| G0-o | open | `net::PosixUdpSocket as group::MulticastSocket::set_multicast_loopback` | 101 |
| G0-o | open | `multicast::HostGroupReceive as core::ops::drop::Drop::drop` | 55 |
| G0-o | open | `multicast::Carrier::up` | 47 |
| G0-o | open | `group_drive::stage::GroupLink as group_transport::GroupTransport::close` | 43 |
| G0-o | open | `session::is_group_endpoint` | 35 |
| stays | receive | `group_step::StepReads::take` | 4,700 |
| stays | told | `engine::group::GroupNotes::answer_owed` | 1,369 |
| stays | receive | `multicast_dispatch::MulticastDispatcher::meet_join` | 1,288 |
| stays | tx | `group_drive::tx_state::GroupTxCore::join_at_once` | 588 |
| stays | told | `multicast_reply_sink::MulticastReplySink as response_sink::ResponseSink::send_reply_parts` | 498 |
| stays | told | `engine::Session::next_group_member` | 498 |
| stays | tx | `group_drive::tx_state::GroupTxCore::push_riding` | 496 |
| stays | receive | `multicast::HostGroupReceive::read_socket` | 495 |
| stays | told | `engine::group::GroupNotes::tell_member` | 454 |
| stays | tx | `group_drive::tx_state::TxWire as send_place::PlaceWire::offer` | 305 |
| stays | choreography | `face::FaceLinkRow::of_group_peer` | 170 |
| stays | choreography | `engine::Session::leave_group_row` | 142 |
| stays | receive | `session_fsm_multicast::SessionFsmMulticastCompiled::process_event` | 135 |
| stays | receive | `multicast_peer::MulticastPeerCompiled::process_event` | 130 |
| stays | choreography | `engine::filter_scope::Reach::group` | 121 |
| stays | tx | `group_drive::tx_state::GroupTxCore::send_unframed` | 112 |
| stays | told | `multicast_reply_sink::MulticastReplySink as response_sink::ResponseSink::send_response_final` | 81 |
| stays | tx | `group_drive::tx_state::GroupTxCore::own_sends` | 78 |
| stays | choreography | `engine::group_at_mut` | 72 |
| stays | tx | `sn::MulticastTxConduits as sn::TxNumbers::mint` | 20 |
| stays | tx | `engine::group::GroupTx::close_link` | 12 |
| stays | tx | `sn::MulticastTxConduits as sn::TxNumbers::next` | 11 |
| stays | told | `multicast_reply_sink::MulticastReplySink as response_sink::ResponseSink::release_replies` | 1 |

### 1.3 The target

| after | the cell, wz | its bodies gone |
|---|---:|---:|
| now | 36,406 | - |
| G0-e | 32,745 | 3,661 |
| G0-f | 27,335 | 5,410 |
| G0-g | 26,335 | 1,000 |
| G0-L | 24,358 | 1,977 |
| G0-o, its open at 6,000 or less | 17,776 or less | 6,582 or more |

A step's deleted bodies leave the cell whole; what the step adds to the link's bodies it folds the
group into is counted in their families, so the image's change is the deletes less that, and the
register row states the image's. The replacement is complete when the cell reads 17,776 or less
(zenoh-pico 11,620; the rest over it is the receive's `StepReads::take`, 4,700 against `rx.c`'s
2,976, and the told job's member reports, read after G0-o), no body of section 1.2 but those
under "stays" remains beside the path that replaced it, and no image's RAM grew.

## 2. G0: a group is a face whose send and member table are its own

Target: the group's row is a face of the one session in every path a face takes. Two things are the
group's, and only these: the face's send (one datagram reaches every member: `GroupTxCore` and the
group's link, below the seam of section 2.1) and its member table (the members as peers of the face:
`MulticastDispatcher`, G0-g). The receive of the group's transport, `GroupStep::read_one`, is
zenoh-pico's `rx.c` and `lease.c` and stays (GKN-2 read it by line).

### 2.1 The seam: a face's push

Every message a face is told, answered or replied is already written by one encoder for a link and a
group alike (`LentDeclaration::written_as`, `crates/wz-session-core/src/lent_control.rs`; the
group's `multicast_tx_declaration` calls it) and lent as one type,
`transport_tx::OutboundMessage`. What differs is the hand above the encoder:

- a link's: `SessionLinkActions::send_declare_entity_in` and its siblings (the record kept for the
  replay, the key gate, the egress gate, the namespace, the interest's envelope), reached by the one
  writer of a change `replay::send_change`, the answer of a peer's Interest `replay::answer_link`
  and the link's `ResponseSink`;
- a group's: `group::tell_group` and `GroupPush::push` (its own writer of a change, its own naming
  by `GroupDeclarations`), `replay::answer_member` into `StageReplies`, and
  `MulticastReplySink`.

The seam is one trait, the face's push: an `OutboundMessage` handed to the face's send, with what
the face states about how it is told (its declare form, its naming of a declaration's key and id,
whether it is told key expressions, retractions, liveliness and filter asks, its egress verdict).
`GroupPush` (`crates/wz-capi-coop/src/engine/group.rs`) is that trait for the group today; it
becomes the face's, and a link's actions implement it over `dispatch_written`. The group's rules
(`GroupDeclarations`: `announced_id`, `names`, `declares_keyexprs`, `retracts`,
`asks_for_liveliness`, `asks_for_filters`) and the link's (`entity_key_on_link`,
`retraction_on_link`) are then two values of one face fact read by one writer, not two writers.
Everything below the push, the group's transmit state, stays the group's (section 3).

The writers above it take the push as a trait object: one indirect call per message of the control
plane (a declaration, an answer's row, a reply), none on a put, which keeps its own leg
(`Session::group_leg`, `put_on_faces`). The receive Ir of a member's Frame and the put Ir are not
moved by any step below; the declare and query paths gain that call.

Read at the start of G0-a (2026-12-17), the push alone deletes no writer. A link's writer of each
kind is a method of `SessionLinkActions` over the link's runtime (`send_declare_entity_in`,
`send_undeclare_kexpr`, `send_interest_final`, ...), with the link's policy around the shared
encoder; the group's is an arm of `tell_group` with the group's policy around the same encoder. Over
a push the group's arms would move into the group's side of it, not go: about -200 to -600 B, and
`send_change` over a trait object would put an indirect call on every image's link declarations.
zenoh-pico has one sender of each message for both transports (the `_z_send_n_msg` family), so the
two writers are a cell with no counterpart all the same. The step that makes them one is G0-L: the
link's writers of each kind lifted above the face's push, so a group face is told by them; it
reopens GKN-4's question at the writer, not at the transmit. It is designed, with measurement,
once G0-g is done, and asks first whether one face type (a generic face, or an enum of the link's
and the group's sends) gives the writers one monomorphic body with no indirect call.

Read for G0-L's design at `9965c630f0` (`api`, `pico-peer-coop`, `pico-client-coop-nostd`): each
image holds one copy of each link writer (`send_change` 947 / 1,043 / 751, one runtime type an
image), so a push as a trait object deletes no copy on the link's side and puts an indirect call on
every control message. The writer is one body over an enum of the link's and the group's sends, the
group's arm under `group`, so an image with no group holds one arm and does not move. Over it go
`tell_group`'s own policy and encoder path (1,425), `Replays::tell_groups` (101) and
`tell_groups_declared` (265): the group's policy (`announced_id`, `names`, `declares_keyexprs`,
its egress) stays as a face fact the one writer reads. The answer's walk (`answer_interest`) is one
body already, over a trait object (in `api` the 1,085 B inlined in `GroupNotes::answer_owed`), and
the group's replies (`StageReplies`, `MulticastReplySink`, about 1,400) are its transmit below the
push: neither goes. The step is taken for its structure, one policy read and one encoder path for
every face, more than for its bytes.

G0-lt goes with it, the lends of a group's row's send part. Five sites lend the part through the
row's send place, each with a closure of its own behind the thin callback `LendTx`, so the image
holds one copy of `LendTx::new::call` for each (`api` at `3123ff3d5f`: five, 1,680 B, 729 over
one body): `GroupNotes::tell_now` (an operation told), `answer_member` (a member's Interest
answered), `group_locked` (the group's link closed), `group_last` (the group asked of its
members) and `answer_owed` (the owed answers). Three of them read the session the same way
(`session.live()`, then one call with the part). The lend is one body over an enum of what it
lends the part for, each arm the call its closure makes today, so the image holds one `call` and
the three reads of the session one; the close's arm stays under the build that closes from the
place. It is G0-L's shape on the side of the place's lends, and lands with it or before it.

### 2.2 The steps

Bytes are `api` / `pdef` / `ship` whole symbols at `80538a862c`. "Goes" is what the step
deletes; "estimate" is the step's net in `api`, the deleted bytes less what the step adds, the added
part estimated from the bodies it is folded into.

| step | goes | bytes now | adds | estimate (`api`) |
|---|---|---:|---|---:|
| G0-L the link's writers of each kind lifted above the face's push (GKN-4 reopened at the writer; G0-a to G0-c folded into it) | `group::tell_group`, `Replays::tell_groups`, `Replays::tell_groups_declared`, `Legs::tell_group` | 1,425 + 101 + 265 in `api` at `9965c630f0` | one writer of each kind over an enum of the link's and the group's sends, the group's policy a face fact | -500 to -1,000 |
| G0-d a group's face made by the one face maker | the row's making and the tables' telling copied in `Groups::make_group_face` (inlined in `Session::settle_groups`, 2,844 / 2,953 / 3,608 in all) | a part of `settle_groups` | the group's row taken by `FaceLinks::take_row`, as an added face's; its tables told by `FaceLinks::link_tables`, its link a group | 0 to -800 |
| G0-e a group's join placed as a link's | `GroupPump::seat`, `GroupRow::place`, the `LendTx` call of `group_last`, the group arms of `Session::look` (`group_after`, `group_last`) | 2,561 / 1,526 / 3,217, and the arms inlined in the look | the join's send part placed by the look's one placing of a link (`owe_placing`, `begin_handshake`) | -1,500 to -2,500 |
| G0-f a group's step the walk's | `Session::group_step` (`step_group`, `answer_owed` inlined), `GroupStep::stop`, `GroupPlace::stop`, `perform_link_duties`'s group copy | 4,806 / 4,626 / 6,375 (`ship`'s `GroupStep::read_one` apart, which stays) | the group's pump stepped by `Session::walk` as a mode of the row's one receive (`LinkRx`'s `face_read::walk::FaceRx` over `GroupStep`, section 2.5), its wait in the receive that mode's take; a `FaceRx`, not a `HandedRx`, as its read stops inside a datagram the socket keeps (`ReadOne::Kept`), which `take_held` states | -2,000 to -3,000 |
| G0-g the member table as the face's peers (GKN-5 (a)) | `MulticastDispatcher`'s `find_by_src`, `depart`, `session_duties`, `peer_zid`, `PeerSlot::leave` as named bodies | 1,087 / 1,316 / 1,070 | one body of the member's peer row | -600 to -1,100 |
| G0-o the group's open one body, read by line against zenoh-pico's `_z_listen_udp_multicast`, `_z_open_udp_multicast`, `_z_multicast_transport_create` and `_z_multicast_open_peer` (4,510 B with their small bodies, section 1.1; read by line in section 2.4) | the open's bodies of section 1.2 (`TransportState::open_group`, `Session::settle_groups`, `GroupFaces::join_group`, `parse_group_locator`, the socket's `drop_sent_by` and `leaving_by`, ...) | 12,582 in the cell | one open of the group's transport and socket, its endpoint read as a link's | -5,200 to -6,950 |

Sum of the estimates of G0-d to G0-g: `api` -4,100 to -7,400; G0-L is estimated by its own
design. Kept: `join_group` (the group's join, zenoh-pico's `_z_multicast_transport_create`), the
member reports told to the program (`next_group_member`, `DirectSink::retract_member`) and
`GroupFace::due_us`. `pdef` moves as `api` does; `ship` by the same bodies and its two stacks'
opens (G2 below).

G0-d was first drawn as the open's groups joined by each row's life. Read at its start
(2026-12-17), that changes what the open answers: the open joins each group at the pace of the
listen persistence, refuses a group on another's port at once, and names the group whose link did
not open, while the life joins at the group's redial pace, and its dial arm joins again only a
group joined once (`join_group_again` reads the face a first join makes). The open's join stays
the open's, as a port's listen does, and G0-d is narrowed to the face's making, which the group's
open had copied from an added face's.

### 2.3 Order, and how the replacement is judged

The replacement is judged once, when it is complete (section 1.3): the cell reads its target, no
old body stands beside the path that replaced it, and no image's RAM grew. Each step lands as it
is ready, with its tests green, and its measured change of every image (`nostd`, `pdef`, `api`,
`ship` and the two MCU images: `deploy/mcu-multicast-e2e` on both triples,
`mcu-freertos-two-session`) written on its register row; a step whose image grows for a while is
neither refused nor split for it. The order takes the choreography first, where the duplicated
bodies are, and the writers and the open last:

1. G0-d: the face's making, which no other step touches.
2. G0-e: the placing, after G0-d, over the open G0-d leaves.
3. G0-f: the step, after G0-e, as the step's try of the place and its owed sends go through the
   placing G0-e made the link's, and after the read turn's L1 and L2
   (`docs/design/read-life-by-events.md`), which change `Session::walk` and `row_turn` for the
   links' rows: the group's row is walked over the shape they leave, its end and due G0-f's.
4. G0-g: the member table, after the read turn's L3, as G0-f decides where the member's row is
   reached from.
5. G0-L: the one writer.
6. G0-o: the group's open, last, read by line against zenoh-pico's at its start.

The MCU images build neither `wz-capi-coop` nor its engine: their group is
`wz-session-mcu`'s `MulticastPump` and `wz-session-lwip`'s `multicast_drive`, with
`MulticastReplySink` and `GroupTxCore`. No step deletes those; a step that moves a body of
`wz-session-core` the MCU images link (G0-f's `GroupStep`, G0-g's dispatcher) is read on them.
`nostd` builds no group (236 B: `opened_group`, `is_group_endpoint`) and must read 0.

### 2.4 G0-o, read by line against zenoh-pico's open

Read from the size ledger's explanation of `pico-api-coop-nostd` of 2026-12-17 (zenoh-pico at
`6a881c21dad1`): each zenoh-pico body as written, each wz body by the functions its DWARF frames
say are inlined into it, the bytes those frames give each. The frames of a body also hold bytes the
ledger files under another family, so a body's parts can sum above its row in section 1.2. Read
again by the same frames when the step starts, since G0-e and G0-f move `settle_groups` and
`join_group` first.

zenoh-pico opens a group in four bodies and reads the endpoint's text with the locator parser
every link uses (`_z_endpoint_from_string`, outside the cell):

| zenoh-pico | B | what it does, by line |
|---|---:|---|
| `_z_listen_udp_multicast` | 1,454 | `__get_ip_from_iface` inlined (`getifaddrs`, the named interface's first address of the family); the receive socket: `SO_RCVTIMEO`, `SO_REUSEADDR`, `SO_REUSEPORT`, a bind on the family's wildcard at the group's port, `IP_ADD_MEMBERSHIP` or `IPV6_JOIN_GROUP` on that interface, then each group of `join` split on `\|`; the socket closed on any refusal |
| `_z_open_udp_multicast` | 575 | the send socket: the interface's address again, `SO_RCVTIMEO`, a bind on that address at port 0, `getsockname`, `IP_MULTICAST_IF` or `IPV6_MULTICAST_IF`; the local endpoint kept, by which the read drops what this member sent |
| `_z_multicast_transport_create` | 593 | the transport: its send function, the batch state, two mutexes, the write and read buffers of the batch size, the SN resolution and initial SNs, the empty peer list, the lease, the link |
| `_z_multicast_open_peer` | 438 | the first JOIN: a random initial SN, the JOIN made and sent on the link |
| `_z_new_link_udp_multicast` | 337 | the link's capabilities and MTU, the group's address read from the locator, its functions |
| `_z_close_udp_multicast` | 288 | the membership dropped, both sockets closed |
| `_z_f_link_listen_udp_multicast`, `_z_f_link_open_udp_multicast` | 257 | the keys `iface`, `join` and `tout` read from the endpoint's map |
| `_z_endpoint_udp_multicast_valid` | 123 | the protocol `udp`, the address checked by the unicast check, `iface` present |
| the rest | 445 | the session's info and zid reads (129 each), the clear, close and free wrappers |

wz's open, the same way:

| wz body | B | its parts, by the frames (B) | zenoh-pico's counterpart | target |
|---|---:|---|---|---:|
| `TransportState::open_group` | 5,055 | the plan of the link's keys (`LinkPlan::laid` 477, `Plan::resolve` 194, `LinkPlan::resolve` 117, `sender` 256, `first_interface_in` 189, `iface_selector` 38, `wildcard` and `peer` 106); the two sockets (`lay_link_told` 457, `joined_on` 376, `sent_from` 195, `join_groups` 72, `loop_back` 97, `set_multicast_interface` 124, `join_group` 120, `set_option` 86); the receive half (`HostGroupReceive::of` 325, `beside` 179, `halves` 170, the buffer `GroupRx` 111 and its closures 180, `zeroed_bytes` 51); the host's joiner (`HostGroups::join` 560: the port table, the loopback policy, the socket config) | `_z_listen_udp_multicast`, `_z_open_udp_multicast`, the buffers of `_z_multicast_transport_create`: about 2,250 | 2,600 |
| `Session::settle_groups` | 2,746 | `listen_retrying` 312, `open_groups` 286, `first_group_steps` 208, the plan read twice (`plan_group` 158 and 132, `set_plan` 157), `group_judged` 112, `join_group_face` 108, the row's and face's places (`make_to` 81, `make_place` 79 and 74), the lock and the sleep of the retry | `_z_open`'s calls of the two bodies below, no body of its own | 900 |
| `GroupFaces::join_group` | 1,632 | its own 806: the group's `MulticastParams` made from the profile and the endpoint's stated values at each join, the member cap judged, the row placed with its driver and its core; the errors' mapping 163 and 77 | `_z_multicast_transport_create` and `_z_multicast_open_peer`: 1,031 | 1,100 |
| `parse_group_locator` | 1,359 | the keys' walk `read` 657 and its closure 235, its own 234, `filter` and `map` 229, `locator_grammar` 137, and 281 of `heapless` filed under `language` | `_z_endpoint_udp_multicast_valid` and the key reads: 380 | 450 |
| `drop_sent_by` | 645 | the socket filter of the member's own datagrams (`OwnSourceFilter::of` 348 and its closures 231) | none: the read drops them by the local endpoint, as wz's receive does too | 0 in the zenoh-pico preset (section 5) |
| `OpenHold::group_table` | 298 | `init_in` 196 | none: the peer list starts empty | 298, stays (GKN-5 (b) not built) |
| `leaving_by` | 285 | `set_multicast_interface` 116, its own 96 | inside `_z_open_udp_multicast` | 0, folded into the socket open |
| `keep_in` | 179 | the port a group of port 0 was given, kept for its joins again | none: zenoh-pico binds the locator's port | 0 in the zenoh-pico preset (section 5) |
| `set_multicast_loopback` | 101 | the `multicast-loopback` policy | none: the system's default | 0 where the policy is the system's default (section 5) |
| the close, the receive's drop, the carrier, `is_group_endpoint` | 282 | | `_z_close_udp_multicast` and its wrappers | 282, stays |

The target of the open job is the sum of the last column, 5,630 B or less against zenoh-pico's
4,510: the cell then reads 17,776 or less, section 1.3. The step is built in three walks, each a
commit that lands as it is ready and whose image change goes on the register row:

1. The endpoint read as a link's: the group's endpoint parsed by the one endpoint parse
   (`wz_session_core::endpoint`), its keys `iface` and `join` read from it as zenoh-pico reads
   them from the endpoint's map, its other keys under `multicast-locator-keys` as they are today.
   Goes: `parse_group_locator`'s own key walk (`read`, `kept_metadata`).
2. The two sockets as zenoh-pico's: one plan read once (the interface by name, the bind address
   and the egress), the receive socket and the send socket made by one body each, the stated keys
   (`bind`, `ttl`, `dscp`) and the policies (`multicast-loopback`,
   `multicast-link-requires-iface`, the destinations of `group-destinations`) each read only in a
   build whose switch carries it. Goes: `LinkPlan` (`laid`, `resolve`, `sender`),
   `leaving_by`, and in the zenoh-pico preset the port table (`port_of`, `keep_in`) and the
   socket filter.
3. The transport made once: the group's `MulticastParams`, its stated values and its member cap
   read at the open where its plan is (`plan_group`, read once, not again by `set_plan`), and
   the join reduced to the row's placing G0-e made the link's and the first JOIN. Goes:
   `settle_groups`'s second reading of the plan. The parameters are made at the join again
   (section 2.10): made at the open they were kept until it.

The MCU images open their group in `wz-session-mcu` over their own stacks and parse its endpoint
with `parse_group_locator`: walk 1 is read on them and must not grow them; walks 2 and 3 do not
reach them.

### 2.4.1 G0-o4, the halves written where they are held: the six parts

Read 2026-12-18 from the size ledger's `--explain` of `pico-api-coop-nostd` at `7fa31a59d7` (walks
1 to 3 of section 2.4 on their first base) and its line table for `open_group`. Every figure with a
file and line is that table's; the open's other bodies are read by their symbols alone, since the
line table names no body but `open_group`.

**1. Scope.** The group's halves from the host's sockets to the places the session holds them in:
`HostGroups::join` and `join` (`host_group.rs`), `HostGroupTransport::halves` and
`HostGroupReceive::of` (`multicast.rs`), the stack's answer (`IpLinks::open_group`,
`TransportState::open_group`), and `GroupFaces::join_group`, which takes the halves apart: the
transport into the group's row (`GroupRow::place`), the receive into the row's place
(`GroupPlace::join`).

**2. The wz bodies.** The open in the api image, by symbol: `TransportState::open_group` 4,309
(driver 3,926, sessions 301, heap 82), `Session::settle_groups` 3,256 (transport 1,748, sessions
1,095, driver 413), `GroupFaces::join_group` 2,540 (2,258, 177, 105), `parse_group_locator` 1,343
(1,090 and 253 of `heapless`): 11,448 B against the 12,582 of section 1.2, the steps G0-e and G0-f
having moved bodies into `settle_groups` and `join_group` as section 2.4 foresaw. Of
`open_group`'s 4,320 B in the line table, the halves' own making and handing:

| line (at `7fa31a59d7`) | what | B |
|---|---|---:|
| `multicast.rs:1534` | `HostGroupReceive`'s fields written (`Self { read: ManuallyDrop::new(read), own, group, keeping, .. }`) | 352 |
| `multicast.rs:2113` | `HostGroupTransport`'s fields written (`transport: Self { write, group, carrier, receive: None }`) | 143 |
| `host_group.rs:204` | the halves made into the joiner's result (`Ok(HostGroupTransport::halves(..))`) | 163 |
| `group_transport.rs:738` and `:-` | the stack's buffer and the halves passed on | 58 |
| `transport/state.rs:-`, `:943`, `:964`, `ip_stack.rs:1181` and `:-` | the answer handed up the two layers | 131 |
| `multicast.rs:-`, `host_group.rs:-` | no source line: frames' entries, exits and spills, the copies among them | 366 + 214 |

**3. zenoh-pico's same work.** zenoh-pico writes each socket where its link holds it
(`vendor/zenoh-pico/src/link/multicast/udp.c` @
`ret = _z_udp_multicast_listen(&self->_socket._udp._sock`) and the transport into the session's
(`vendor/zenoh-pico/src/transport/multicast/transport.c` @
`z_result_t _z_multicast_transport_create(_z_transport_t *zt, _z_link_t *zl,`): no value of a link
or a transport is returned and moved.

**4. Causes.** The halves are made as a value at the bottom (`host_group.rs:204`), answered up
three layers as a `Result`, and taken apart at the top, each half then moved into a place of its
own; the fields are written once either way. What the copies cost is the result's moves, which the
table bounds: the 163 and 58 and 131 B of the handing, and at most the 580 B no line holds.

**5. Target structure.** The two places handed down instead of the value handed up:
`GroupJoiner::join` and `SessionLinks::open_group` given the row's place of the transport and
the place of the receive (as a link's open is given its body's place, `BodyPlace`,
`session_drive.rs`), each half written there by its constructor. The transport is not held in the
row as itself but inside the row's link and its driver (`GroupRow::place` builds
`ReadyDriver::over(link, ..)` around it), so its place exists only once the row's link is laid
out around an unwritten transport: `GroupRow::place` and `SessionLink` change shape, and every
stack's `open_group` (eight link kinds, the either links' two arms by `GroupHalves::left` and
`right`) takes the places.

**6. Steps and the completion proof.** What the structure deletes, upper bounds from the table,
less what it writes:

| | api |
|---|---:|
| the result made and handed (`host_group.rs:204`, the stack's and the transport state's handing) | -352 |
| the copies among the bytes no line holds, at most all of them | -580 |
| the fields' writes (`multicast.rs:1534`, `:2113`): written in place, the same writes | 0 |
| `join_group`'s taking apart (`let transport = halves.transport`), not in the line table | not read |
| the places passed down four layers, and the row's link laid out around an unwritten transport | not read; a spike's |
| **new minus deleted, at most** | **-932** |

At most 932 B of the open's 11,448, and at least the 352 B the handing's lines hold: the size of a
diet, and the only way to it changes the row's link and every stack's group open. G0-o4 is
therefore not built as its own step. The halves' handing goes with walk 3's rest, the transport
made once, where `join_group` is rewritten and takes them apart; the larger cell of the open is
`settle_groups` and `join_group` (5,796 B against zenoh-pico's `_z_multicast_transport_create`
and `_z_multicast_open_peer`, 1,031 B), which needs their own line tables, read next.

### 2.5 G0-f, the group read as a mode of the row's one receive

Decided 2026-12-17: a group's step is walked by the same `Session::walk` and the same
`FaceRead::walk_beside` as a link's, with the group as a mode of the row's receive (`LinkRx`'s
`FaceRx`). Inlining the group's choreography at the head of `walk` was refused: it would leave a
body that this shape then has to delete again. The wait in the group's receive stays. It keeps one
system call per datagram, as zenoh-pico's receive with its socket timeout does, and that was
measured against zenoh-pico (`WAKE_LEFT_MOST_MS`, `awaited_alone`). In the new shape the wait is
the group mode's `take_held`, not a loop of its own.

What it ends: two monomorphs of the walk (`walk_rx` over `LinkRx` and over `StepReads`) become
one. Two hands become one: `GroupHand` goes, and the row's one hand is `DirectSink`. The walk
of every row is one body (`Session::walk_read`): `Session::group_step` and `step_group` keep
only what a group's step does around it (the bound and the deadline, the hold and the lock, the
walk's begin), and the engine's `GroupStep::run` with `GroupPlace::step`'s part-making go.

The walk's state lives with the step. `StepReads` carries a step's walk on the stack between
`begin` and `settle`: `Begun` (the reading, whether the due came, whether a read may stop
inside a datagram, the stop), the bound, the reads made, the datagram kept, and the end. A receive
walked call by call keeps that state where the calls find it. So it moves into `GroupStep`, and
the parts (table handle, socket, holder's sends, chains, counters) are lent again at each call as a
view over the group's place. The parts are references, built where `GroupPlace::step` built them
once. RAM grows by the walk's state in each group's step: about 40 B (a u64 reading, four flags, a
bound, a count, and an end of 16 B), in the engine's group row and in the MCU's `MulticastPump`.
The stack peak does not grow, since the view is the parts a step already held. Both are measured
at the step that makes them, and the RAM is weighed at the completion verdict (section 2.3).

The hold of the row's send place, which the step's own sends leave through, is taken by the walk
before the walk's hand as `step_group` takes it (waited for where the step owes sends, tried
otherwise). It is lent to the group's receive for that walk and taken back before the walk
returns. The group's records lie where a link's lie, beside the receive (`RowRead`'s `beside`),
so the walk's one hand-making makes the group's `DirectSink` there too.

| step | does | goes | adds |
|---|---|---|---|
| G0-f1 | the stop made by a step's begin | `GroupStep::stop`, `GroupPlace::stop` | a stop flag in `Begun` |
| G0-f2 | the walk's state kept by the step (session-core) | `Begun`, `StepReads`'s fields | `GroupStep`'s walk state, the view lent each call |
| G0-f3a | the group's run of waits walked by the face's walk: the wait the receive's `take_held`, the lock let go and the turn owed through the hand (`EventSink::waits`, `EventSink::owes_turn`), the step settled by the walk's end (`FaceRx::end`) | `StepReads::run`, `RunReader`, `GroupHand`, `Leaving`, `FaceRead::walk_on` | `StepClock`; the run's state in the step's walk |
| G0-f3 | the group a mode of the row's receive: each `FaceRx` call on a group's row made on the step's reads, made anew for the call (`GroupPump::reads`); the group's records beside the receive (`RowRecords`); the hold lent to the walk's begin (`HeldLend`); a leave the begin of a step whose stop is asked | `GroupStep::run` (engine), `GroupLent`, `GroupPump::lend`, `GroupPlace::step` (kept for the place's tests), the second `walk_rx` | a group arm in each of `LinkRx`'s `FaceRx` methods, `RxCall` |
| G0-f4 | a leave a walk whose stop is asked: the stop asked in the row's cells, the row's one step made (`Session::step_group`), its sends owed so the place waited for (`GroupPump::owes_sends`), the group let go of after it; a session dropped unclosed leaves its groups as its close does | `leave_group`, `GroupPump::leave`, the drop's leave with the place's hold taken unlocked (`DirectFace::let_go_owned`) | `GroupPump::ask_stop` |
| G0-f5 | the group's due armed by the walk's tail as a link's (`Session::group_step`), from the row's word and its tick (`GroupPump::due_us`); a look arms only a pump that holds no session, for an end left unread | `GroupFace::due_us`, `session_due_us`, `drive_owed`, `join_under_way`, `RowCells::row_due`, `RowDue`, `GroupPump::lend_to_face`, `withdraw_from_face`, `group_after`'s arm after a step | `GroupPump::due_us`, `GroupFace::end_unread` |

G0-f2 changes no image's code path: it moves state and keeps `StepReads` as a view, so the MCU's
step (`GroupStep::step`) and the engine's run read as before. Its RAM is the 40 B above. G0-f3
is the one that deletes. The MCU images keep `GroupStep::step` over the view and lose nothing.


### 2.6 G0-f6, a group's step one walk of its own reads

A link's row is stepped by the row's walk over the link's receive (`Session::walk_read`); a group's
row by one walk of the group's own reads (`GroupPump::walk`, `GroupPlace::walk`), made once for
the walk over the member table, the transport, the members' chains and `host`, the step's own
sends, handed the hold of the row's send place its maker took (`Session::step_group`). The reads
let the hold go once those sends are made, before any record is handed out (`GroupHost::sent`),
as the lend did; a begin that finds the session ended reads nothing after it. The row's receive is
a link's alone, and `Session::hand_of` makes no group's hand.

Goes: the eight group arms of `LinkRx`'s `FaceRx` (`begin`, `take_held`, `serve`, `time_now`,
`holds_input`, `holds_whole_unit`, `established`, `end`), `RxCall` and its calls `Begin`,
`TakeHeld`, `Serve`, `End` and `Walk`, `HeldLend` with `GroupPump::lend_held`, `take_lent` and
`end_lend`, and `GroupPump::session_step`. Test: `a_steps_walk_lets_its_hold_go_before_it_hands_out_what_it_read`
(`engine::group`), red where the walk hands a member's arrival out while the hold stands.

### 2.7 G0-f's other half: the group's turn, look and leave as a link row's

Read at `d3a5045ba3` (the code) and the size ledger's `--explain` of `pico-api-coop-nostd` at
`7fa31a59d7` (the bytes, each body whole with what is inlined into it; its share of the job is
section 0.7's line read). A group's row keeps three paths of its own beside a link row's. All
three are in `wz-capi-coop/src/engine/direct.rs`:

| the group's body | B | what it does | the link row's same work | becomes |
|---|---:|---|---|---|
| `group_turn` | 267 | the row's turn: given to an owner, a look, the step, a look again | `row_turn` (1,418), whose first line sends a group's row here | `row_turn`'s one turn: the step its walk, the look its look |
| `group_step` | 483 | the step's guard (a session held), the receive's wait, the answer owed, the pump armed | `walk` (371) | the walk's arm for a group's column |
| `group_life`, with `group_look`, `group_first`, `group_locked`, `group_input`, `group_after`, `group_last` inlined | 3,202 | the session's hold, the life's input (`look_input`), the life told (`core.look` over `DirectIo`), the life armed or ended, the gets ended; and the group's own facts: its end read and judged, its rest, its join's session seated and its send part placed, the asks it owes, its pump armed | `look` (1,787, and 5,275 of its closures): the same hold, input, tell, arm and end | `look` itself, the group's facts read at the points a link's are: the end and the judgement where a link's end is read, the seat and the send part as a link's placing (`face.left`, already shared) |
| `GroupPump::seat` | 1,042 | a join's session moved into the row's column, its records beside it | a link's placing of its halves | the look's placing |
| `leave_group_rows`, `leave_group_row`, `let_group_go` | 731 | a stop step, then the pump let go | a link's close in the look (`end_with_links`, the end read off the slot) | the close of a link row |
| | 5,725 | | | |

zenoh-pico has no body for any of these. Its group is a transport, and the three task functions
are the transport's own (`src/transport/multicast/read.c`, `lease.c`). In wz the link's life
machine (`core.look`) already drives a group: its dial is the join (`look_input`'s group arm).
What is the group's own is the frame around it, written a second time.

**Target.** The frame goes: the session's hold, the input read, the tell, the arm and the end, as
the link row writes them once. The group's facts stay as arms of the one look and walk: the end
read and judged, the rest, the seat as a placing, the asks, the pump's arm. Estimate: of the 5,725
B, 1,500 to 2,000 stay as arms, so 3,700 to 4,200 go. That is about the half of the choreography
G0-f's first estimate did not count (section 0.7).

**The proof before the steps (probes, measured before any step).**

1. **The group's look through `look`.** `group_life` and its inlined parts are deleted. `look`
   takes a group row, with the group's facts at the points named above. Measured in `api`,
   `pdef` and `nostd`. Held by the group tests of `wz-capi-coop` (`tests::group`,
   `host_group`).
2. **The group's turn through `row_turn`.** `group_turn` and `group_step` are deleted, and the
   step is `walk`'s arm. Measured the same way.
3. **The leave as a link's close.** `leave_group_row` and `let_group_go` are deleted. The close
   walk (`leave_group_rows`) reads the row's end as the look does.

Each probe that measures a loss is a step of G0-f in that order. One that does not names what it
added.

### 2.8 G0-s: a group's session opened at its join, one design with G0-o

Section 2.7's three probes leave the frame's largest part where it is. A group's row turns as
look, step, look, where a link's row turns as step, look. The first look is there to seat a
join's session that the transport answered after the join returned (`GroupPump::seat`, called
by `group_after`). The send part is then placed after it (`group_last`), and the place is held
for it before the lock (`group_first`). Only one transport answers a join later: a program's
(`wz_runtime_coop::app_link`, feature `app-link`, `GroupOpen::UnderWay` while the program has
not said). Every stack's socket answers at the call that joined
(`GroupReceive::opening`'s provided answer `GroupOpen::Joined`,
`wz-runtime-coop/src/group_transport.rs`). The life already reads an answer under way as a dial
pending (`join_answer`, `LinkInput::DialPending`). A rejoin is already the life's redial, the
group's dial being its join (`look_input`'s group arm). So the two-phase join, written then
seated at a look, serves one transport and costs every image.

zenoh-pico opens a group in one pass of its open, with no seat
(`src/transport/multicast/transport.c` @ `z_result_t _z_multicast_open_peer(`, section 2.4):

| zenoh-pico | B | what it does |
|---|---:|---|
| `_z_listen_udp_multicast`, `_z_open_udp_multicast` | 2,029 | the two sockets, joined in the call |
| `_z_multicast_transport_create` | 593 | the transport made at once, its peers empty |
| `_z_multicast_open_peer` | 438 | the first JOIN |
| the link, the keys, the checks, the close, the wrappers | 1,450 | as section 2.4 |
| | 4,510 | |

wz's open and seat, each body whole at `7fa31a59d7` (its job share is the line read the size
ledger is asked for, `group_life|group_turn|group_step|::seat|group_after|group_last|leave_group`):

| wz body | B | what it does | becomes |
|---|---:|---|---|
| `TransportState::open_group` | 4,320 | the two sockets and the receive half | G0-o (section 2.4.2) |
| `Session::settle_groups` | 3,256 | the open's walk of the groups, the retry, the first turn of each row (`first_group_steps`) | G0-o; the first turn goes with the seat |
| `GroupFaces::join_group` | 2,620 | the session written in the row's place unopened, the halves, the parameters | the join opens the session it writes where the transport answered |
| `parse_group_locator` | 1,343 | the endpoint's keys | G0-o walk 1 and WS-2a |
| `GroupPump::seat` | 1,042 | the session opened at a look once the transport answered, the records made beside it | gone: the join opens its session (`open_group_join`), and a look that finds a program's late answer calls the same body |
| `group_life`'s `group_first`, `group_after`, `group_last` | in its 3,202 | the place held for the seat, the seat, the send part placed after it | the send part placed by the join under the open's lock; the look's seat arm built with `app-link` alone |
| `group_turn`, `group_look`, `group_step` | 750 | the look before the step | `row_turn`'s order, step then look (section 2.7, probe 2) |
| `leave_group_rows`, `leave_group_row`, `let_group_go` | 731 | the stop step, the pump let go | the link row's close (section 2.7, probe 3) |

**Target.** The open job holds zenoh-pico's shape: the sockets, the transport made and its
session opened in one pass of the join, the first JOIN, at the open job's target of 4,500 B
(section 0.4). The choreography job reaches 0: no seat, no second turn order, no second close.
A program's transport keeps its later answer as a pending dial whose answer opens the session
through the same body the join calls.

**Steps, each landable and held by `wz-capi-coop`'s group tests.**

0. **G0-s1a, the send part placed once.** The part reaches the group through its row, whichever
   join the row holds, and sends nothing while that join's session is unopened, so the open places
   it as it joins the group (`Session::open_groups`) and no look places one. A look reads before
   the session's lock what it will change (the step's end, the stack's answer, the life's time) and
   takes the row's place then, so no look is made again for the place: `group_life`,
   `group_first`, `group_moves`, `group_after` and `group_last` are one `group_look`, under one
   take of the session. The seat at a look stays for G0-s1 and G0-s1b.
1. **G0-s1, the join opens its session.** The join's caller opens the session the join wrote, where
   it lies, under the lock and the slot the join was made under (`open_group_join`): the open's
   walk of the groups, and a look that joins a lost group again. A program's later answer
   (`app-transport`) is opened by the look that finds it, through the same body, and one it
   refuses is given up as one it never answers is. `GroupPump::seat` is gone from every build, so
   G0-s1b is folded here. A build whose stack answers every join holds no answer under way in
   the life: no `Asked` stand, no join given up.
2. **G0-s2, the row's one turn.** With no seat owed before a step, a group's row turns by
   `row_turn` (step, then look); `group_turn` and `group_look` go, and `group_step` is
   `walk`'s arm.
3. **G0-s3, the leave as a close.** Section 2.7, probe 3. **G0-s4** moves the group's joins by the
   link's one life machine: `JoinLife` and `move_group_life` are a second copy of it, where
   zenoh-pico reopens a lost group by the task that reopens a link (section 2.9).
4. **G0-o's walks** (section 2.4.2, probes (a) to (e)) on the open as G0-s1 leaves it.

Before G0-s1 the line read gives the bytes of each part named "in its 3,202" above. Each step's
measure goes on its register row.

### 2.9 G0-L: a group face told by the one writer of what a face is owed

Read at `d3a5045ba3` (the code) and the `--explain` of `pico-api-coop-nostd` at `7fa31a59d7`
(each body whole). zenoh-pico has one sender of a declaration, an undeclaration and an Interest for
every transport (`src/net/primitives.c` @ `z_result_t _z_send_declare(_z_session_t *zn, const _z_network_message_t *n_msg) {`,
over `_z_send_n_msg`). A multicast transport is told what is declared when it is declared, by
that sender (`src/net/primitives.c` @ `|| (zn->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE)`). Its
multicast-only part is the transport's send of the message, counted in the job's tx (744 B,
section 0.1). The told job of a group is 0 there.

wz tells a group by a path of its own, beside the one writer of what a face is owed:

| what | wz body | B | the faces' same work | becomes |
|---|---|---:|---|---|
| a declaration told to the groups as it is declared | `Replays::tell_groups_declared` | 1,171 | the row's told set owes it to every face whose bit is clear (`session_tables/told.rs`), written by `tell_owed` | the group's face owed it as any face is; goes |
| a change told to each group a row's links reach | `Replays::tell_groups`, `Legs::tell_group`, the groups' arms of `retract`, `end_interest` and `announce_key` | 101 and inlined | the told set's bit and the owed retraction kept beside it | goes |
| each change's words for a group | `group::tell_group` | 1,679 | `send_change` 954, over `SessionLinkActions` (`send_declare_entity_in` 441, `send_interest` 898, `tell_keyexpr` 119) | the group's arm of the one writer, over an enum of the link's and the group's sends; the group's rules (`announced_id`, `names`, `declares_keyexprs`, `retracts`, `asks_for_liveliness`, `asks_for_filters`) a fact of the face that writer reads |
| an operation told to the group under its place | `GroupNotes::tell_now` and its `LendTx` closure | in G0-lt's 1,680 | the writer's send under the face's place | the writer's |
| a member's Interest answered | `GroupNotes::answer_owed`, `answer_group` | 1,465, 135 | `answer_link` and the link's owed answer (`owed_answer`) | the face's answer, owed across steps as a link's is |
| a member's query replied | `StageReplies::offer`, `MulticastReplySink` | about 1,540 | the link's `ResponseSink` | the face's sink over the group's send; `MulticastReplySink` stays while the MCU images' group (`wz-session-mcu`) uses it |

The told sets need no room for the group. They hold one bit per place of the engine's face table.
A group's face is a place of that table (G0-d, `FaceLinks::take_row`), so each set already has
its bit. What a group is owed at its join and which retractions it is told are each a fact of
the group's face, read off its `GroupDeclarations`, so the wire of each preset stays its upstream's
and no policy is added:

- **What stands, at a join.** zenoh-pico's session opens its transport before any declaration
  can be made, so a first join is owed nothing that stands. Its multicast transport lost to its
  lease is opened again by the same reopen task as a link
  (`vendor/zenoh-pico/src/transport/multicast/lease.c` @ `f._fut_fn = _z_client_reopen_task_fn;`),
  which sends every declaration and Interest standing in the session's cache once it is open
  (`vendor/zenoh-pico/src/net/session.c` @ `if (!_z_network_message_slist_is_empty(s->_declaration_cache)) {`),
  on by default (`vendor/zenoh-pico/cmake/feature_config.cmake` @ `set(Z_FEATURE_AUTO_RECONNECT 1`),
  and wz's redial is always taken (`deploy/wz-config.toml` @ `switch = "Z_FEATURE_AUTO_RECONNECT"`).
  zenoh tells a new group face nothing (`zenoh/src/net/routing/gateway.rs` @
  `tables.data.hats[region].mcast_groups.push(face);`). So a first join marks every row that
  stands told to the group's face. A join again of `Entities` and `Mapped` leaves the marks
  clear, and `tell_owed` writes the group what stands once its first JOIN has left
  (`GroupFace::owes_keyexpr_ask`'s rule: a member drops a frame of a session whose JOIN it has
  not heard). A row declared while a join is under way is owed and written then too. A join
  again of `Subscribers` and `None` marks every row as a first join does.
  Today a join again is told only the liveliness subscribers' asks (`Groups::ask_group`,
  `ask_liveliness_of`), the part of zenoh-pico's cache that is an Interest. Telling it every
  declaration as well is the one change of the wire, and it moves wz to zenoh-pico's wire.
- **Retractions.** zenoh-pico sends every undeclaration on whatever transport it holds
  (`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_send_undeclare(_z_session_t *zn, const _z_network_message_t *n_msg) {`),
  and each is of a declaration that transport was sent, as made or from the cache. zenoh
  retracts nothing on a group: it adds each group to a subscriber's propagation
  (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `for group in self.multicast_groups(ctx.tables) {`)
  and `unpropagate_subscriber` walks the owned faces alone. With the first join's marks, the
  rows a group's face holds told are every row that stood at its first join and every row told
  as made, which are the rows today's walk retracts, so `Entities` and `Mapped` are told the
  retractions they are told today. `Subscribers` clears the mark with nothing written
  (`GroupDeclarations::retracts`), as today.

The tests of G0-L1 name both: a join again of `Entities` is told a declaration that stood
before it, and of `Subscribers` is not; a first join is told no row that stood before it, and
the retraction of such a row is told to `Entities` and not to `Subscribers`.


**Not told work.** The member reports in section 0.7's told row (`DirectSink::retract_member`
1,176, `next_group_member` 501, `tell_member` 501) are the members as peers: a departure's
declarations retracted, connectivity's came and went. They are G0-g's, the member table as the
face's peers, and move out of the told row.

**Target and estimate.** With the told job measured whole, the group keeps its arm in the one
writer and its send. Goes: `tell_groups_declared` 1,171, `tell_groups` 101, `tell_group`'s
own walk and policy (about 1,000 of its 1,679, the rest the arm), `tell_now`'s lend, and the
answer's second owing. Adds: the group's arm of the one writer and its face facts, about 500 to
800. Estimate: -2,000 to -3,000 in `api`, and -500 to -1,000 more with the replies through the
face's sink. `pdef` moves as `api`. `nostd` builds no group and reads 0. The MCU images keep
`MulticastReplySink` and `GroupTxCore`.

**The proof before the steps.**

1. **G0-L1, the probe and the first step.** The group's face is owed through the told sets and
   written by `tell_owed` over the enum send. `tell_groups_declared`, `tell_groups`,
   `Legs::tell_group` and the groups' arms of `retract`, `end_interest` and `announce_key`
   go, with the join's marks and their tests above. Measured in `api`, `pdef` and `nostd`.
2. **G0-L2, the answer.** A member's Interest is answered as a link peer's, owed across steps the
   same way.
3. **G0-L3, the replies.** A member's query is replied through the face's `ResponseSink` over
   the group's send.

### 2.10 G0-j: what a group's join and open held twice, or at one value

Read by the line table of `pico-api-coop-nostd` at `189f264aa9`, each cut measured as a ceiling
before it was made. A part went where the build holds one value of it, where it is derived from
another, or where the group held it twice; two bodies merged that still held such a value gave
back little (group-declare-writer, section 3).

| what was held | now | api |
|---|---|---:|
| a batch window opened at a join | a window opens when the session asks for one | not read alone |
| the group's parameters, read off its plan at the open and kept until the join | read where the join is made, from the plan it is handed | -472 |
| where a join stands, in the life and beside it | in the life | -220 |
| `HostGroupTransport`'s receive half, held by a transport used whole | the halves alone: `HostGroupTransport` sends, `HostGroupReceive` reads (`SplitGroup`) | -392 |
| the egress and the hop limit of a link's joined socket, and the hop limit in its plan | set on the socket that sends; a scouting socket answers by the one it hears with and keeps both | -784 |
| the dialect a group is told in (`GroupDeclarations`), in a build that states one | a constant there, the others behind `group-dialects` | -1,480 |

The second line takes back part of walk 3 (section 2.4): the parameters were read at the open so
that the join made none, and a copy of them waited in the plan for it. The rest of walk 3, the
plan read once, stands.

zenoh-pico sets the egress on the socket it sends on (`_z_open_udp_multicast`) and none on the one
it joins (`_z_listen_udp_multicast`), as a link's two sockets are here. The joined socket keeps
`IP_MULTICAST_LOOP`, which Windows reads on the receiver for IPv4.

### 2.11 G0-n: what a group is told named by the link's declaration

`GroupDeclare` and `DeclarationReply` named, variant by variant, what `LentDeclaration` names for a
link, and `GroupDeclare::parts` made one of the other at each send; `MulticastReply::Token` was a
third naming of a token's reply. A group's send and a member's answer now state a
`LentDeclaration`, made by `DeclaredKind::declared` and `retracted`, which a link's sends use too.
`tell_group` makes one and sends it at its end. `multicast_tx_declaration` hands it to one body,
`lend_declaration`, so a caller's closure is no longer copied beside a writer of its own.

Without `group-dialects`, `GroupDeclarations` names one value, so what holds it (the join's facts, a
group's plan, the open's config) keeps no byte of it.

`api` -492 on 2.10's tip: `GroupDeclare::parts` -335, `tell_group` -223, `lend_declaration` +124,
`tell_group`'s closure +46, the rest in the bodies that held the values. `nostd` 0.

This is not group-declare-writer (section 3): that step put one writer over the group's own arms;
this one takes the group's own naming out.

### 2.12 G0-r: every kind of reply offered to a group by one body

A reply's parts, a declaration and a Final are each written by a writer of its own, and
`GroupTxCore::offer_reply_body`, what offers the written message at once, was inlined behind each of
them: once for the parts and the Final in `StageReplies::offer` and once more in the declaration's
closure. It is one body out of line now. `StageReplies::offer` itself stays for G0-L3, whose reply
goes through the face's sink.

`api` -576 on 2.11's tip: `StageReplies::offer` -583 with its closure -360, the one body +384, the
rest in the layout. `pdef` -576, `nostd` 0.

### 2.13 G0-u: what a group sends written once, not counted first

Each of a group's sends (a put, a get, a declaration, an INTEREST, a reply, a Final) laid its message
out twice: `encoded_size` ran the writer over a counting sink, and the push ran it again into the
frame. The count chose between a refusal and the push, and a build that sizes no frame by it
(`tx-lend-only`) had no other use for it. The count is made now only inside `size_hint`, where a frame
is sized by it, as a link's is. A message its writer refuses is answered by the push,
`PushOutcome::Refused`, with nothing framed and no number taken; a put and a get read it there.

`lend_declaration` had one body for the two passes of a declaration, so it goes with the first.

`api` -960 on 2.12's tip: `GroupTx::publish` -170, `StageReplies::offer` -156, `try_encoded_len` -126,
`lend_declaration` -124 and its callers' closures -110, `RequestWriter::encoded_len` -109,
`tell_group` -50, `LendTx`'s call -49, `issue_order` -30, the rest in the layout.

### 2.14 G0-v: a member's reply sent straight through the face

`GroupPush::answer` lent a closure a `MulticastReplySink` as a `&dyn ResponseSink`, and each of its
callers made one call through it: a reply, a Final, or the release of a hold a group never raises
(the sink takes the trait's `hold_replies` and `release_replies`, which do nothing). The trait names
the two messages now, `reply` and `final_taken`, and the closures, the sink's table and the holds go.
A reply's parts are lent to the group's writer, where the sink copied them into each reply it
offered and into the Err in its place.

`final_taken` is the one offer of a Final in either build: a build that keeps the answers it owes
leaves one with no room in its query's row, and a build that keeps none drops and counts it as a
reply, which is what the sink did there.

`api` -833 on 2.13's tip: `MulticastReplySink::send_reply_parts` -489, `send_response_final` -81, the
four closures and their tables' entries -324, `GroupPush::answer` -45, `MemberAnswer::entity` -10 and
`reply_query` -96, against `reply` +342 and `final_taken` +80; the vtables -144.
`StageReplies::offer` stays, +17: it is the group's one writer of every kind.

## 3. The withdrawn steps, judged again under G0

- GKN-4 (the group's transmit state a `TxRoute` over a `LinkBody`): its five reasons (the
  `LinkBody::Added` arms, eight conduit send places a group, a compare on every unicast message, a
  room-wait flag in the shared path, the kept batch built again) still hold against moving the
  transmit, and G0-d to G0-g reach none of them. Its question is reopened one layer up as G0-L: the
  link's writers of each kind over a face's push, the group's transmit state (`GroupTxCore`, its
  held datagram, coalescing, the reply quota, its counters) left below the push.
- group-declare-writer (one out-of-line writer of every declaration a group is told, +128): its
  reason still holds for any writer over the group's own arms. A writer shared by a link and a group
  arises only where the link's writers of each kind are lifted off the link's runtime (G0-L), which
  that step did not do.

## 4. After G0

- G2, one open of a group for both stacks (`ship`): `IpLinks::open_group` 7,568 and
  `AppLinks::open_group` 1,364 each build the group's transport; one body builds the halves and the
  stack answers the socket alone. `ship` -3,000 to -5,000, `api` 0. Read after G0-d.
- G4, the doors: `DocumentRows::read_groups` 1,059, `admit_at_open` 2,187 read by the document's
  one reader of rows. `ship` -1,000 to -2,000, no pico image moves.

## 5. Not decided here

- Whether a link's record of its declarations for the replay (`declare_*_recorded`, the heap form)
  is a face fact a group states as "keeps none" or stays above the push in the link's hand: read at
  G0-L's design; it moves no byte of the `api` image, which keeps no record.
- Ruled by the coordinator (2026-12-17), so no longer open: the three bodies of the group's open
  that zenoh-pico has no counterpart of (section 2.4) are each carried by a Kconfig switch of its
  own, off in the zenoh-pico preset, which is the core's default, so that image holds 0 B of them;
  a named profile turns each on. The switches are the kernel's filter of the member's own
  datagrams (`drop_sent_by`), the table of ports a group of port 0 was given (`keep_in`), and
  the setting of the `multicast-loopback` policy. The promise stays one: with the filter off a
  member's own datagram is still never the group's traffic, dropped by its source address as
  zenoh-pico's read drops it (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
  `if (!((a->sin_port == b->sin_port) && (a->sin_addr.s_addr == b->sin_addr.s_addr))) {`) and
  as wz's receive does (`group_locator::sent_by_own`), which a test of the build without the
  switch asserts. Built in walk 2.
