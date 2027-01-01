# A group run by the link's bodies (replacement ONE-group)

Status: design, 2026-12-20, branch `group-session-note-1220`. Kind: **structural replacement
ONE-group, the design tip**. Cell: the group's session in `pico-api-coop-nostd`. It takes the
place of the targets and of the step order of `group-one-face.md`, which stays as the record of
what was read before. Step 1 is written (register row `ONE-group-1`) and the send half of step 2
(`ONE-group-2a`, section 4.1); the receive half of step 2 and the steps after it are not.

Every wz byte is a whole symbol of the size verdict's receipt of `bc7647560a` merged with main
`c8ba9d124d` (api 479,224 B, 9,353 under that main; nostd +0, RAM +0). Every zenoh-pico byte is a whole symbol of the explain
report of 2026-12-20 at `6a881c21dad1`; a figure of a part of a body is the same report's line
table. A target is a bound this design sets, not a reading.

## 1. The reading in one table

| job of the group | zenoh-pico | wz today | wz after | how |
|---|---:|---:|---:|---|
| receive, its members and their lease | 5,414 | 9,791 | 2,390 | the link's receive; what is the group's own stays (3.1) |
| keep-alive and JOIN | 891 | 888 | 950 | two duties of the link's upkeep |
| turn and life | 0 | 7,395 | 200 | the link's turn and the link's life |
| open and close | 1,118 | 6,705 | 1,170 | one body, the row placed as a link's is |
| the send | 0 | 2,530 | 250 | the link's sender, as `common/tx.c` is one |
| declarations, replies, events | 0 | 4,737 | 520 | the link's writers |
| **the group's session** | **7,423** | **32,046** | **5,480** | |
| a member's entities retracted | 218 shared | 1,273 | 1,273 | `DirectSink::retract_member`, the declarations lane's |
| the sockets | 3,525 | 2,850 | 2,850 | under zenoh-pico's already; kept |
| the locator | 468 | 2,162 | 700 | the endpoint reader the image holds |
| the JOIN's codec | 1,797 | 968 | 968 | under zenoh-pico's already; kept |
| **all bodies named for the group** | **13,213** | **39,299** | **11,271** | |

The sums of zenoh-pico leave out what it lists of the group to the program (846 B, section 2.3),
whose wz twin is the table of links and is not among the 39,299. The aim given for the cell is
about 7,000 B, zenoh-pico's multicast transport (6,598 B in `src/transport/multicast`); the bound
here is 5,480. Section 3 gives the reason of each body over its twin.

## 2. zenoh-pico, line by line

### 2.1 The group's own bodies

| file:lines | body | B | what it does |
|---|---|---:|---|
| `rx.c`:38-85 | `_z_multicast_recv_zbuf` | 263 | one read of the socket, the sender's address beside it |
| `rx.c`:87-108 | `_z_multicast_recv_t_msg` | 119 | a read and the decode of one message |
| `rx.c`:120-158 | `_z_multicast_remote_addr_to_endpoint` | 403 | a member's address as a locator, for the connectivity event |
| `rx.c`:161-177 | `_z_find_peer_entry` | 57 | the member of a source address |
| `rx.c`:179-231 | `_z_multicast_handle_frame` | 298 | an unknown member's frame dropped; the sequence gate; each record to `_z_handle_network_message` |
| `rx.c`:233-369 | `_z_multicast_handle_fragment` | 766 | the same gate, the member's two buffers, the whole message to the same body |
| `rx.c`:371-466 | `_z_multicast_handle_join` | 702 | a new member admitted, a known one renewed, one that no longer fits dropped |
| `rx.c`:468-546 | the dispatch, KEEP_ALIVE, CLOSE | 354 | one `switch` on the message |
| `rx.c`:548-566 | `_z_multicast_update_rx_buffer` | 138 | the read buffer made again once lent away |
| `read.c`:31-103 | the process, read and read-task bodies | 538 | a loop of the two above |
| `lease.c`:84-160 | `_zp_multicast_lease_task_fn` | 612 | silent members dropped, the next look at the least lease of them |
| `lease.c`:48-82 | `_zp_multicast_failed_result` | 244 | a lost transport to the reopen task the unicast one has too |
| `lease.c`:162-182, 43-46 | the keep-alive task and its send | 393 | nothing sent since the last tick: one KEEP_ALIVE |
| `lease.c`:184-199, 31-41 | the JOIN task and its send | 498 | one JOIN an interval, one hold of the send lock |
| `transport.c`:31-114 | `_z_multicast_transport_create` | 540 | the buffers, the sequence numbers, the state |
| `transport.c`:116-162 | `_z_multicast_open_peer`, `_open_client` | 415 | the first JOIN, written before the open returns |
| `transport.c`:164-182 | close and clear | 163 | |
| `peer.c`:129-150 | the member's clear, copy, size, eq | 189 | |
| `rx.c`, inlined headers | `transport.h` 331, the slice headers 73 | 404 | in the one symbol of `rx.c`:120-546, 2,984 |
| the rest | the sequence lists' copy 173 and decrement 141, two predicates 13 | 327 | |

There is no other state: `_z_transport_multicast_t` is the `_common` part every transport has, its
member list and its JOIN's sequence numbers. The states it knows are the three of every transport
(open, reconnecting, closed).

### 2.2 The bodies it shares with unicast

These are not the group's bytes on either side. The wz column names the body that does the job for
a link today, and that does it for a group after this replacement.

| zenoh-pico | B | wz, for a link | B |
|---|---:|---|---:|
| `common/tx.c`: one sender, `peers == NULL` for a group (:87, :142) | 3,703 | `PlaceState::push_within`, `chain_from` | 3,553 |
| `_z_handle_network_message` | 707 | `LentWalk` and the record's hand | in `StreamFlow::receive`, 3,941 |
| `_z_transport_peer_common_*` | 384 | `PeerCommon` | inlined |
| `_z_connectivity_peer_connected`, `_disconnected`, the event's copies | 1,008 | the face's told changes | inlined |
| `_z_transport_common_clear` | 85 | `drop_receive` | inlined |

### 2.3 What it tells the program of a group

`_ze_admin_space_query_handle_pico_transport_0_multicast_peers` 438,
`_ze_admin_space_encode_multicast_peers` 188, `_zp_multicast_info_session` 136,
`_zp_multicast_fetch_zid` 84. wz reads a member off the same table as a link's peer.

## 3. wz, by the same jobs

Today a group is a row of the one table of faces, and beside the link's it has a store, a life, a
turn, a look, a receive, a sender, writers and an open of its own.

### 3.1 The receive

| wz body | B | after | why |
|---|---:|---:|---|
| `StepReads::take` | 4,891 | 0 | `StreamFlow::receive` and `dispatch_unit` do it for a link |
| `StepReads::take_held`, `serve` | 1,304 | 0 | `RowRx::take_held`, `RowRx::serve` |
| `RejoinPair::fragment` | 898 | 0 | the link's reassembly too; with one caller it goes back into `fragment_in_face`, as it lies in the client's image, which grows by about 550 |
| `RejoinBuf::clear` | 83 | 0 | the link's, in the client's image too; not the group's byte |
| `perform_link_duties`, `SessionFsmMulticast`, `session_duties` | 435 | 0 | a second machine of a transport's states; the link's holds them |
| `MulticastDispatcher::find_by_src` | 454 | 454 | zenoh-pico's `_z_find_peer_entry` and the address it compares, 460 |
| `meet_join_seated` and the JOIN arm of `take` (about 420) | 1,083 | 1,100 | zenoh-pico 702 and the lists' 314; the arm moves out of `take` |
| `depart`, `PeerSlot::leave`, `MulticastPeer`, `from_wire`, `peer_zid` | 643 | 350 | zenoh-pico's drop of a member in `rx.c` and `lease.c`, 126 and part of 612 |
| KEEP_ALIVE and CLOSE arms, the lapse sweep | in `take` | 186 | zenoh-pico 190 of `rx.c` and the rest of 612 |
| the link's receive choosing the peer by the source | 0 | 300 | new lines in `dispatch_unit` and `control_unit`, no new body |

`dispatch_unit` reads the link's one `PeerCommon`, its sequence gates, what it was heard at and its
fragment markers, through `ReadFor { actions, peer }`. A member's row holds the same `PeerCommon`
and the same reassembly pair. So the receive of a group is the link's with `peer` taken by the
datagram's source: once a datagram, on the arm of a socket that gives a source. A stream never
asks. A datagram of an unknown member is dropped whole, as `_z_multicast_handle_frame` does.

### 3.2 What the three group turns do that the link's turn does not

`Session::group_look` (3,172), `Session::settle_groups` (2,488) and `Session::step_group` (2,802)
were read against `look`, `open_links` and `walk`.

| body | does as the link's does | does that the link's does not | after |
|---|---|---|---|
| `group_look` | reads the clock, the end of the read, the life's wait; arms it; tells the faces; ends the gets | waits in a state "joined" until a step has run on | the state goes: zenoh-pico's open returns a transport that is up |
| | asks the group's members once the JOIN left | | `replay_face`, the turn a link's declarations are told in |
| `settle_groups` | makes the row, opens at the pace of a listen locator, judges a refusal, runs the first turn | opens two sockets and shakes no hand | `open_links` over the same walk of rows |
| `step_group` | takes the row's send place, walks the read beside the hand, settles the due word | sends a JOIN each interval | a duty beside the keep-alive's |
| | | drops silent members, keeps the keep-alive to the least of their leases | an arm of `lease_deadlines`; the least lease set where a JOIN or a leave changes it |
| | | waits in the socket's receive inside the walk | goes; the link's wait is the session's (4, the third risk) |

Three things are the group's own: the JOIN's duty, the members' lapse and the sockets. zenoh-pico
has a task for each of the first two (`lease.c`:101-199) and no other group code in its drive.
Every other line of the three is the link's job done again and goes, with `group_turn` 112,
`group_step` 257, `read_group` 140, `leave_group_rows` 443, `leave_group_row` 77,
`let_group_go` 217, `RowSends::write_own` 77, the two clocks and the hold of the place 98.

### 3.3 The life

`JoinLife` is a second life machine: Idle, Asking, Asked, Joined, Up, Waiting, Rested, Ended. Its
twins in `UnicastLink` are Idle, Dialing with the dial owed, Dialing with it pending, none, Up,
Backoff, Held or Closed by the same two marks, Closed. The machine's inputs are already there:
`Open`, `DialPending`, `DialMade`, `DialRefused`, `Established`, `Ended`, `Tick`. A group joins at
`dial`, and `begin_handshake` answers `Established` since a group shakes no hand. `RetryPace` is the
one both use today.

### 3.4 The open

| wz body | B | after |
|---|---:|---:|
| `settle_groups`, `join_group`, `open_group_join`, `GroupRow::place` | 6,246 | one body, 1,100: the parameters, the sockets asked for, the link's record placed, the member table made |
| `GroupRows::over`, `group_at`, `group_at_mut` | 390 | 0: the row is the face's |
| `opened_group`, `is_group_endpoint` | 69 | 69 |

zenoh-pico's create, open, close and clear are 1,118.

### 3.5 The send

`SendPlace` is the sender of both already; what is twice is what holds it. `GroupTxCore::push_riding`
534, `offer_reply_body` 384, `send_unframed` 112, `own_sends` 78, `TxWire::offer` 285, `GroupTx` 770,
`hold_tx` and `try_tx` 223, the three `multicast_tx` writers 113 and the counters of a JOIN 31 go to
the sender of the link's record. `join_at_once` 888 stays: it holds the JOIN's whole encoding, for
which zenoh-pico has `_zp_multicast_send_join` 233, `_z_t_msg_make_join` 349 and `_z_join_encode` 659.

### 3.6 The declarations, the replies, the events

zenoh-pico has no body of its own here: a group is sent each declaration and each reply by
`_z_send_n_msg`, and it is told nothing when it comes up (`_z_interest_push_declarations_to_peer` is
called for a unicast peer alone, `manager.c`:245 and `accept.c`:149). `tell_group` 511,
`next_group_member` 469, `StageReplies` 330, `MemberAnswer` 197, `tell_groups` 240, `answer_group` 57
and the four copies of `LendTx`'s call 2,211 go to the link's writers. `tell_member` 508 and
`FaceLinkRow::of_group_peer` 214 become the link's told change of a member's row, 520 bound for the
member's address and group in it, for which zenoh-pico has 403 and part of 702.

### 3.7 The locator

`parse_group_locator` 1,449, `read_udp` 427, `udp_link` 226 and `read_udp_endpoint` 60 read the
endpoint's text, its address and its config. `read_endpoint` (662), `read_link_config` (561) and
`socket_addr` (235), which every locator of the image goes through, read the same three. What is the
group's: `iface` found, the extra groups of `join`, the family of each checked against the group's.

## 4. The steps

Each lands by itself with its tests green and its measured bytes on the register's row, and none
leaves the old path beside the new one.

| step | what stays | what it deletes | net, at most |
|---|---|---|---:|
| 1. the life | `UnicastLink`, `Session::look` | `JoinLife`, `group_look`, `move_group_life`, `open_groups`, `first_group_steps`, `judge_group`, `open_group_join` | 320, measured |
| 2. the record | `SessionLinkActions`, `StreamFlow::receive`, `dispatch_unit`, the link's turn, upkeep and close | `StepReads`, `GroupStep`, `step_group`, `group_step`, `group_turn`, `GroupPlace`, `GroupPump`, `GroupRow`, `GroupRows`, `join_group`, `RowSends`, `GroupTxCore`'s copies, `leave_group_rows`, `SessionFsmMulticast` | 17,208 |
| 3. the writers | the link's writers of a declaration, an Interest and a reply | `tell_group`, `LendTx`, `StageReplies`, `GroupNotes`, `MemberAnswer`, `next_group_member` | 4,217 |
| 4. the open | `open_links` | `make_groups`, `settle_groups`, `make_group_face`, `groups_open` | 2,444 |
| 5. the locator | `read_endpoint` | `read_udp` and `parse_group_locator`'s own reading | 1,462 |

The last column is what the bodies deleted take less what replaces them, the targets of section 1,
which bound it and are read nowhere yet: 25,651 in all. A size of the deleted bodies alone says
nothing of a step: step 1's were 4,900 and it gave 320, the making of a join having moved into the
one look. Read with each piece of a group's open out of line, over step 1:

| part | B | goes with |
|---|---:|---|
| the group's own record made, opened, ended and let go of | 4,799 | step 2 |
| the open's walk of the groups | 2,444 | step 4, before what it adds to the link's walk |
| the plan, the parameters and the judgment of a group refused | 981 | stays |

Step 2 is the receive (9,791 to 2,390), the send (2,530 to 250), the beacon (888 to 950), what is
left of the turn (4,090 to 200) and the record's part above (4,799 to the 1,100 of section 3.4). It
is done when `join_group`, `GroupPlace::open`, `GroupRow::place`, `GroupPump` and `GroupRows`
are in no image, and the group's row takes 10,968 B or less on the host.

### 4.1 The two halves of step 2

The send half lands first (`ONE-group-2a`). A group's row holds a link's record in the place of the
group's own transmit state: `SessionLinkActions` over the stack's datagram link, or over a datagram
socket where the device is another (raw Ethernet, a program's link). `GroupTxCore`, `TxWire`,
`GroupDriver`, `GroupSide`, the second batch buffer and the three clocks of a wait are gone from this
engine. No sender is written for a group; what is named for it calls the bodies a link has:

| of the group | calls, of the link |
|---|---|
| `send_join` | `advertise` for the sequence numbers, `send_unframed` for the message |
| `send_message` | `dispatch_network_message_in`, `flush_express` |
| `end_behind` | `flush_open_batch`, `send_unframed` of a Close, `leave_established` |
| `count_link_as` | `TransportMetrics::open_link` |
| `end_auto_batching` | `close_and_drain`, `flush_open_batch` |

One stage was added to `DispatchStage`, `OfGroup`: a group is offered each message of a session
where a link is sent its own, and its sender waits for the link's room where it stands, the group
having no peer whose acknowledgement ends the wait.

Read at `fdc478ee5c` over main `bb10d98c37`: api -1,861, pdef -1,310, nostd +0, RAM +0 in each. The
ring a group's link sends from is the group's own, of the group's batch, claimed beside its receive
buffer, so a link's slots keep the links' batch; over `1bbd4f667f` that cost -48 of the api. The
bodies of `GroupTxCore` and its driver took 2,388 of the api. `GroupTx` grew by 1,215, most of it
`join_at_once` 1,170, into which the JOIN's encoding went; `place_group_link` takes 1,038, and
`place_actions` 697 is a body of its own, which `place_link_session` held inlined before.

The receive half is what is left. In the api at `2b2d19c132`:

| part | B now | target |
|---|---:|---:|
| the receive: `StepReads` 5,970, `meet_join_seated` 1,067, `RejoinPair` and `RejoinBuf` 795, the member's lookup, leave and duties 1,421 | 9,253 | 2,390 |
| the turn: `step_group` 2,739, `group_step`, `group_turn`, `read_group`, `let_group_go`, `leave_group_row`, `write_own`, `own_sends` | 3,757 | 200 |
| the record: `TransportState::open_group` 2,069, `place_group_link` 1,038, `GroupRows::over` 579, `group_at` 63 | 3,749 | 1,100 |
| **the receive half** | **16,759** | **3,690** |

It deletes the names the step is done by that are left: `join_group`, `GroupPlace::open`,
`GroupPump` and `GroupRows`; `GroupRow::place` went with the send half. It also takes the copy of
the group's parameters out of the row: the row is 11,224 B on the host with it and 10,968 or less is
asked.

The member table and its rows stay, as zenoh-pico's list does. No type is added: the group's
sockets are a kind of the link's placed sockets, and its session is the link's record placed at the
established state. That placing is one transition of `session_fsm_unicast`, from its first state,
required by the multicast transport, so a build with no group has none of it.

What this can fail on, in the order it is to be found out:

1. RAM at the open. A group's row holds the link's record in the place of its own state. Step 2
   reads both with the RAM verdict before it is sent.
2. The client and the put. No line is added to a path a stream takes; step 2 reads the instruction
   counts of put and get in a session with no group, and nostd stays at +0.
3. The wait inside the group's receive saves a poll a datagram. Step 2 reads the group's receive
   with the link's wait; if it costs instructions, that wait is asked of the drive's owner as a wait
   of every datagram socket, never as the group's.
4. Other engines use `MulticastDispatcher`, the walks of `multicast_rx.rs` and `GroupTxCore`
   (`wz-runtime-tokio`, `wz-session-mcu`, `wz-session-lwip`). They leave this image at step 2; they
   leave the tree when those engines' groups run on the link's record, and until then the two are not one
   body in the tree.

## 5. What zenoh-pico does not do

Nothing here is taken away by this replacement. Bytes are the line table of `189f264aa9`, parts of
the bodies above, so a switch would give back no more than these.

| what | B | where it goes |
|---|---:|---|
| a member's Interest answered in parts over several steps | about 300 | the link's owed answer |
| the wait in the group's receive (`take_run`, `await_member`) | about 460 | step 2, the third risk |
| an interface found for a group whose locator names none | about 110 | the sockets, kept |
| a bound on the members and a count of the JOINs refused | about 80 | the member table, kept |
| a group asked for its members' keys and tokens when it comes up | about 280 | the link's replay |

## 6. What it needs of other lanes

| file | place | lane |
|---|---|---|
| `engine/direct.rs` | `row_turn`, `look`: the group's arms gone; `seat_wait` and `session_turn` not changed | the drive's |
| `drive.rs`, `session_actions.rs` | `ReadFor`'s peer by the source; JOIN in `control_unit`; the member arm of `lease_deadlines` | the receive's |
| `erased_socket.rs`, `stream_link.rs` | done in the send half: a group's link is a datagram link over a socket that sends to one address. A socket that gives a source is the receive half's | the link's |
| `session_actions.rs` | done in the send half: `advertise`, `send_unframed`, the stage `OfGroup` | the sender's |
| `DirectSink::retract_member` | called as today | the declarations' |
| `app_link_table.rs`, `app_transport.rs`, `app_link.rs` | not changed; `parse_group_locator` keeps its signature | the application link's |

## 7. Read again on 2027-01-01: what the group grew since 0.2.0

Section 1 read the group before the features it has gained since. This section reads it again, as the
design of the first replacement that answers the size growth against 0.2.0
([release-growth.md](release-growth.md), R4). It adds no target to section 1 and no row to the register.

Forms differ and are never added across: sections 1 to 6 are the api image. The symbols of 7.2 and 7.3
are the delivered Linux MT library, 0.2.0 (92d19565c3) against b02cb8c61ec. Step 2's bytes (7.4) are
the Windows verdict image. Nothing here was built for this section.

### 7.1 zenoh-pico's token knowledge

Section 2 leaves out how zenoh-pico knows a member's tokens, which the group's node machine decides in
wz. The bodies are shared with unicast links; bytes are symbols of the zenoh-pico control library of the
MT build.

| file:lines | body | B | what it does |
|---|---|---:|---|
| `interest.c`:365-431 | `_z_interest_process_declares` | 851 | a declaration kept by its number, handed to the matching Interests |
| `interest.c`:433-506 | `_z_interest_process_undeclares` | 627 | the reverse |
| `interest.c`:508-522 | `_z_interest_process_declare_final` | 261 | the end of an answer handed on |
| `interest.c`:531-573 | `_z_interest_process_interest` | 628 | the peer's Interest answered |
| `interest.c`:575-595 | `_z_interest_peer_disconnected` | 283 | each local Interest told a peer is gone |
| `interest.c`:597-638 | `_z_interest_replay_declare` | 395 | a new Interest told what is kept |
| `liveliness.c`:37-73 | `_z_liveliness_process_remote_token_declare` | 674 | a token kept in one map by its number alone |
| `liveliness.c`:76-101 | `_z_liveliness_process_remote_token_undeclare` | 382 | removed and told |

It asks nothing of whether a node is the same life, and keys a token by its number and not by its member,
which wz does not copy. The push of a session's own declarations (`interest.c`:194-201) is to a unicast
peer alone.

### 7.2 By job, the delivered MT library

Symbols named for the group, each given to one job by its name; a body inlined into a caller counts
there. `declare::remote`, `table_view` and `KeyMeets` serve links too and are left out (15,176 B at
0.2.0, 16,598 B at the tip). A line of "other" is what no job matched.

| job | 0.2.0 = bound | tip | grown | what takes it back |
|---|---:|---:|---:|---|
| receive, members, lease | 30,593 | 41,207 | +10,614 | the receive half of step 2 (api 9,253 to 2,390) |
| keep-alive, JOIN, turn, life | 21,004 | 31,150 | +10,146 | the receive half of step 2 (api "turn" 3,757 to 200) |
| open and close | 10,072 | 13,064 | +2,992 | the record part of step 2, and step 4 |
| send | 12,231 | 19,723 | +7,492 | none: the send half of step 2 is on main already |
| declarations, replies, events, asks | 24,932 | 28,551 | +3,619 | step 3 |
| sockets | 9,279 | 14,759 | +5,480 | none: the group follows its interface, which 0.2.0 did not |
| locator | 1,789 | 1,819 | +30 | step 5 |
| JOIN codec | 210 | 210 | 0 | |
| other | 24,281 | 30,072 | +5,791 | not read |
| **all** | **134,391** | **180,555** | **+46,164** | |

### 7.3 The old bodies left

Names the group's node machine deletes (register row `group-node-machine`, branch
`group-step2-code-b-1231` at 0b327ef2cc4): `NodeDebt`, `AskAgain`, `began_again` and `first_to_lapse`
have no definition, field or use left; the definitions still found by `resumes`, `takes_back` and
`ask_tokens_again` are other types' and free functions. Two small judgements stay in the table beside
the machine, in `multicast_dispatch/nodes.rs`: a frame's head that says nothing of its node is gated
by the row without it (`admit_member_head`, and `judge_head` for one from an address the node was not
met at last), and `node_due_ms` drops a due ask where members are not scoped.

What the steps of section 4 still delete, as read in the tip's MT library (before step 2 moves any of
them), each type whole:

| step | bodies | B |
|---|---|---:|
| 2, receive half | `GroupStep` (`read_one` 8,990, `own_sends` 4,251), `StepReads` (`judge_owed` 1,832), `Session::step_group` 8,979, `group_step` 2,011, `group_turn` 880, `leave_group_row`, `GroupRow`, `GroupPump`, `GroupRows`, `SessionFsmMulticast` | 30,878 |
| 3 | `LendTx`, `tell_group`, `StageReplies`, `GroupNotes`, `MemberAnswer`, `next_group_member` | 19,695 |
| 4 | `Session::settle_groups` | 3,532 |
| 5 | `parse_group_locator` | 1,323 |
| **left** | | **55,428** |

`MulticastDispatcher::meet_join_seated` (8,970 B) is not in it. Section 3.1 keeps that work as the
group's own, about 1,100 B in the api image, while the register row `ONE-group` names it in
`deletes`. Which of the two holds is decided when the receive half is written on the node machine's
join.

Send, sockets and what no job matched (+7,492, +5,480 and +5,791: +18,763 together) have no step that
names a body of theirs, so the delete list of this design is not complete for the growth.

### 7.4 The node machine's bytes

The register row `group-node-machine` states none. Two tables of the Windows verdict image, each over
its own base:

| base to tip | generated machine | dispatcher | `declare::remote` and tables | capi | sum |
|---|---:|---:|---:|---:|---:|
| 7a1752918dd to 0f8973759a1 (first step) | +20,399 | +12,043 | +7,129 | | +38,828 |
| fa3be043208 to cca0e45622d (later) | +17,570 | +922 | +5,532 | -8,876 | +16,883 |

The first sum is the ship text of that step and the only reading of a whole image, from an older tip.
The second is the sum of the 120 largest moves alone (none under 197 B); the total of that tip was not
read. No named deletion is known to pay either.

### 7.5 What this says of the condition

The bound is each job's 0.2.0 value. By 7.2 and 7.3:

- **Before the node machine** the group is 46,164 B over and the steps left delete 55,428 B, so what
  replaces those bodies has 9,264 B. In the api image the replacements are set at about a fifth of what
  they delete, about 11,000 B here. Where the JOIN's body goes too the room is 18,234 B. **This is
  not settled either way.**
- **With the node machine** what 7.4 reads comes on top. The two cannot be added: the forms differ, and
  the machine's capi figure already takes `GroupNotes` bodies that step 3 counts. On these readings the
  group alone is not likely to reach 0.2.0.

This is arithmetic over symbols of two forms, not a measured build.

### 7.6 Order and owners

The design is read on the node machine's branch, `group-step2-code-b-1231` at 0b327ef2cc4, where its old
bodies are deleted; the byte tables of 7.2 are of a tip without it. The node machine (step 2 of the
group-knowledge design, register row `group-node-machine`) lands first, and its owner holds
`multicast_dispatch.rs`, `multicast_dispatch/nodes.rs`, `peer_row.rs` and `declare/remote.rs` of the
core and `engine/direct.rs`, `group.rs`, `pinned.rs` and `registry.rs` of the coop engine, most of
which the steps here touch too.
The receive half of step 2 here comes after it and moves the reading into the link's receive; it calls
`MulticastDispatcher::meet_join_*` and `judge_head` as the "kind's own half" of section 3.1 and judges no
life itself. Steps 3 to 5 follow. No step leaves its old path beside the new one.

