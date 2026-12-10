# Multicast at zenoh-pico's bytes and below its instructions (lane mcast-parity)

Status: design, 2026-11-30, on \`def2719abe\` (int-1130a). Scope: the GROUP job of the twin
(\`pico-api-coop-nostd\`) and the multicast cells of the Linux performance matrix. It names where the
group's 45 KB and its extra instructions per message lie, designs one structure that is below
zenoh-pico on both, and steps there over the designs it must fit: U1 (\`u1-one-session-core.md\` on
\`u1-core-1130\`), U3 (\`u3-closed-link-set.md\` on \`u3-links-1130\`), U5
(\`u456-advanced-group-kinds.md\` on \`u456-design-1130\`), group-face G0 to G6
(\`docs/c-abi-migration/group-face.md\`) and the Windows I/O structure (\`win-io-structure.md\` on
\`win-path-1130\`). Nothing here was built or measured by this note.

## 0. Readings

**Bytes.** The explain report of the twin at \`def2719abe\` (\`explain-pico-api-coop-nostd.json\` of the
size ledger, zenoh-pico at its pin \`6a881c21dad1\`). The GROUP job is 55,681 B by the plan's
classifier; the 64 owners whose path names the group, the multicast transport, its JOIN or its
members sum to 55,697 B, and this note reads that sum. zenoh-pico's GROUP job is 10,598 B:
\`src/transport/multicast/rx.c\` 3,189, \`src/link/transport/udp/udp_multicast_posix.c\` 3,188,
\`lease.c\` 1,293, \`transport.c\` 1,192, \`src/link/multicast/udp.c\` 891, \`read.c\` 618,
\`src/transport/multicast.c\` 217, \`udp_multicast.h\` 10. Its send (\`src/transport/common/tx.c\`) is
the unicast one and lies outside the job, as does \`sync_group.c\`. The excess is **45,099 B**.

**Instructions.** \`docs/size/win-budget/ir-multicast.md\` 1.2 and 7.9, the fourth reading (the
\`PICO_CMP_TRANSPORT=multicast\` arm, callgrind, inclusive Ir a message):

| cell | wz | zenoh-pico | excess |
|---|---:|---:|---:|
| M1 receive, Ir per message | 4,808.0 | 3,531.9 | 1,276.1 |
| M2 send, Ir per put | 3,814.5 | 2,554.8 | 1,259.7 |

The lane's fifth and sixth readings (the put 2,838.0, then 2,448.1; the receive 3,098.7) were taken
on its own arm, on a read the twin and driver lanes have since replaced by the row turn
(\`CoopEngine::group_turn\`, \`pass_on_kept\`; \`ir-multicast.md\` 7.12). Rows of that lane that are
in this tree: P3, the kernel's drop of the own datagram (\`MulticastSocket::drop_sent_by\`); G4, a
publication's size from its parts (\`lent_push::publication_len\`); W8, the plain put's groups leg
(its test \`a_bare_put_through_its_filter_reaches_the_group\` is in \`tests/group.rs\`). No reading of
\`def2719abe\` exists. **MP0**: the main session reads the arm at \`def2719abe\` before MP1, and
every Ir figure below is re-based on it; the columns here start from the fourth reading.

## 1. Where the 45 KB lies

### 1.1 By owner, in seven classes

| class | owners (B) | sum | zenoh-pico's counterpart | its bytes |
|---|---|---:|---|---:|
| A. a second table of groups beside the faces | \`wz_capi_coop::engine::group\` 9,241, \`host_group\` 1,170, \`group_step\` 1,174, the engine's group functions (\`join_group\`, \`upkeep_group\`, \`group_turn\`, \`step\`, \`publish\`, \`leave\`, ...) 538, \`group_transport\` 73 | 12,196 | \`_z_multicast_transport_create\`, \`_z_multicast_open_peer\`, \`multicast.c\` | 1,409 |
| B. the member table: a machine per row, an arrival walk copied into each reader | \`wz_session_core::multicast_dispatch\` 20,403, \`multicast_peer_lost\` 664, \`sce_forge_runtime::membership\` 463, \`multicast_peer_rows\` 216, \`multicast_params\` 147, \`session_fsm_multicast\` 86, the rest 140 | 22,119 | the peer list, the JOIN arm of \`_z_multicast_handle_transport_message\`, \`lease.c\` | about 2,500 |
| C. the link's open | \`wz_runtime_posix::multicast\` 7,709, \`group_locator\` 1,529, \`runtime_posix::group\` 150, \`ipv6_groups\` 109, the rest 63 | 9,560 | \`udp_multicast_posix.c\`, \`link/multicast/udp.c\` | 4,079 |
| D. the walk and the JOIN codec | \`multicast_rx\` 2,881, \`codecs::join\` 252, \`multicast_join\` 231, \`transport_join\` 214, \`join_decode\` 192, \`rejoin_fragment\` 11 | 3,781 | \`rx.c\` less its JOIN arm, \`read.c\` | about 3,300 |
| E. the send: a stage of lanes and records | \`multicast_tx\` 1,690, \`group_drive::tx_state\` 1,577, \`stage\` 900, \`shared\` 348, \`driver\` 220 | 4,735 | none in the job: \`_z_send_n_msg\` and \`_z_transport_tx_send_t_msg\` are the unicast ones | 0 |
| F. a member's asks and the group's own declarations | \`multicast_reply_sink\` 1,499, \`wz_capi_port::group\` 307 | 1,806 | the session's one Interest answer (\`src/session/interest.c\`, TABLES) | 0 |
| G. D3, a member's declarations kept apart | \`multicast_member_scope\` 1,500 | 1,500 | the same fact in the session's shared tables: a declaration's id with its peer (\`_z_declare_data_t\`'s \`_peer\`, the write filter's \`_z_filter_target_t\` \`{decl_id, peer}\`, a peer's \`_remote_resources\` freed with it in \`peer.c\`) | 0 in the job |
| | | **55,697** | | **10,598** |

### 1.2 By body

Each figure is the group owners' lines in the body, with the whole body after it; the bodies are
named as the explain names them, module paths and generic arguments dropped.

| body | group lines / whole | what the lines are | class |
|---|---:|---|---|
| \`GroupStep::{closure#3}\` | 9,570 / 11,808 | the walk of one datagram: the JOIN arm (judge, admit, arrival told, patch, refusals), the frame's and fragment's admission (\`multicast_dispatch\` 5,613), the frame walk (\`multicast_rx\` 2,600), D3 (481) | B, D, G |
| \`TransportState::open_group\` | 7,386 / 11,085 | the locator parsed again (\`group_locator\` 1,411), the interfaces and sockets laid (\`multicast\` 4,744), the joiner (\`host_group\` 1,170) | C |
| \`Connectivity::declare\` | 4,349 / 6,999 | \`multicast_dispatch\` 4,248: the arrival walk, inlined three times (\`member_snapshots\`, \`member_rows\`, \`member_row\`) | B |
| \`CoopEngine::{closure#0}\` | 3,533 / 11,960 | \`multicast_dispatch\` 3,055: the told walk's \`announced_member\` (the arrival walk again), \`take_untold\`, \`first_untold\` | B |
| \`GroupPlace\` | 3,281 / 4,308 | the group's place: its socket half, the step's parts, the table's place | A |
| \`<FromFn as Iterator>::next\` | 2,801 / 2,817 | the arrival walk's own instances (\`member_zid_from\`, \`next_group_member\`, ...) | B |
| \`Core::join_group\` | 2,623 / 6,874 | the second table's join: seat, pump, stage | A |
| \`CoopEngine::group_turn\` | 1,552 / 3,432 | the second table's turn | A |
| \`GroupPlace::build\`, \`GroupSlot\` | 2,316 / 2,892 | the table's rows made in place, a machine per row | A, B |
| \`MulticastDispatcher::session_duties\`, \`::depart\` | 2,212 / 2,527 | each row's machine reset when the link goes; a departure held untold | B |
| \`Plan::fill_unspecified\` | 819 / 819 | an endpoint with no interface laid per interface | C |
| \`<GroupTxCore as GroupTxAnswers>::write_join\` | 558 / 1,370 | one of the four JOIN writers | E |

Three facts carry most of it. The group is a second table beside the face rows with its own
join, turn, place and send state (A, 12,196 B, group-face's A row). The member table holds a
table-engine machine of about a kilobyte per row and walks its rows in admission order by a
generic iterator that every reader copies (B: 10,104 B of \`multicast_dispatch\` lines lie in the
three readers' bodies alone). And the link is opened by parsing the locator a second time and laying
sockets per interface in one body (C). The walk itself (D) is at zenoh-pico's size already.

## 2. Where the extra instructions lie

### 2.1 Receive, 1,276.1 a message

From \`ir-multicast.md\` 7.9 (12,473 reads for 12,000 messages, one read a datagram):

| layer | Ir a message | zenoh-pico | what wz does past it |
|---|---:|---:|---|
| the read thread and task, their own | 337.3 | 572.0 read task + 246.0 executor, with its \`recvfrom\` | |
| the deadlines gathered under the session's lock (\`link_wait\`) | 549.6 | 0 | gathered per datagram, since a read reads one |
| the dial role's face, at rest, turned (\`face_turn\`) | 389.9 | 0 | the session's bookkeeping per datagram |
| the groups' step, its own: the wait in the receive (309.4 with the blocking \`recvfrom\`), the pump out of its place and back (93.5, three copies), the registry's settle (49.9), two takes of the session (46.2), the rest | 746.9 | in the read task above | the move, the settle and the takes per datagram |
| the pump's step, its own | 313.8 | | the stop, the carrier, the beacon's due, the input gate, per datagram |
| the receive half: the datagram, then a receive that finds none | 221.0 | | 24,483 receives for 12,000 datagrams |
| the walk: member, SN gate, frame, records | 2,250.0 | 2,692.0 (\`_z_multicast_handle_transport_message\` and the handling) | below zenoh-pico |

So the excess is what one read costs, paid once a datagram: the read's layers (337.3 + 549.6 +
389.9 + 746.9 + 313.8 + 221.0 = 2,558.5) against zenoh-pico's 839.9 above its handling, less the
walk's 442.0 below it. The walk, the SN gate and the hand-out are not the excess.

### 2.2 Put, 1,259.7 a put

| part | wz | zenoh-pico | excess | in this tree since |
|---|---:|---:|---:|---|
| the read thread: the put's own datagram looped back, woken, read and dropped | 234.7 | 87.0 | 147.7 | P3 drops it in the kernel on Linux (\`drop_sent_by\`) |
| the door outside the publisher's publish | 168.0 | 213.0 | -45.0 | |
| the write filter and the general publish: the faces walked twice, the session taken twice, the session's own subscribers searched twice, the faces' send places tried, \`leg_of\`, \`send_on_links\`, \`live_to_publish\` | 1,289.0 | 423.0 | 866.0 | W8 sends the plain put to the groups from the plain way |
| the groups' publish (\`publish_to_groups\` against \`_z_write\`) | 1,961.0 | 1,670.0 | 291.0 | G4 takes S1b's count (373.0); the rest is S2's lane push, \`push_deferred\`, the empty window's flush, two indirect calls of S4 (U3 G1 took one) |
| \`main\` outside \`op_put\` | 162.0 | 161.8 | 0.2 | |

The parts sum to the two readings within 0.2. By the fifth and sixth readings those rows bring the put to 2,448.1 (0.96)
on the lane's arm; what this tree keeps of them is MP0's to read. What stays by structure is the
put under the session's lock (\`put_on_groups\` under \`&Core\`, \`ir-multicast.md\` 7.12), the frame
put on a lane and taken off again when a lane holds nothing (S2), and the group's own leg beside
the faces' (\`GROUPS_LEG\`).

## 3. The end state

One structure, the group as zenoh-pico's transport and a wz face at once:

### 3.1 A peer is a row

A member is a row of the group face's peer rows: its source address (the key, compared first), its
receive gates (\`PeerRx\`: zid, role, the SN of each channel and priority, the patch level, the
lease and when it was last heard), its place in the order of admissions, and its state as a byte of
the transport chart (U5-7: the member machine's states are rows of the one chart; no table-engine
instance per row). About 100 B a row against more than a kilobyte today; zenoh-pico's
\`_z_transport_peer_multicast_t\` is the same columns. Every reader of the members walks the rows
by one out-of-line cursor (in admission order) or the face plane's peer chain (U5-1); nothing
copies a walk into its body.

### 3.2 The group is one face

The group is a face row of kind \`Group\` (group-face section 3, U1 section 3.2): its session half
in the core's \`FaceRow\` (U1 K3a), its read half in the row's read slot (U1 S1 with K3b's
columns), its send half in the row's send place, whose parts are the group's transmit state
(group-face G2). Its link is the closed set's group link (U3 G1 and G2, landed), opened from one
plan (U3 TL3, U5-4). No second table, no seat, no pump moved out of a place: the row is stepped by
the one look and walk every face row is (U1 S2).

### 3.3 One read, one walk

A ready group socket is read once into the row's receive buffer: on Linux the read task blocks in
the receive half's \`recvfrom\` (the own datagram dropped in the kernel by P3); on Windows W1 reads
the ready socket before the session and drops an own datagram there, and W5 posts the receive into
the row's buffer. The walk reads the batch's transport messages in place: a Frame resolves its
member by one compare of the row the last datagram came from and, failing it, a scan of the address
column; its SN is compared with the row's gate column (\`sn::precedes\` on the channel and priority);
each network message is handed by a direct call to the session's one record hand (U1 S1's
\`RecordHand\`, \`one-receive-walk\` S2) as a range of the receive buffer, with no copy and no
\`IterationEvent\` through a \`dyn\` sink. A JOIN admits or renews a row; a Close or a lapse frees it.
The session's bookkeeping, the beacon and the members' leases run at the row's due word, not per
datagram.

### 3.4 One write into the batch

The group row's send place holds zenoh-pico's \`_wbuf\` form: one batch buffer, the next SN of each
channel and priority, and one datagram held when the socket refused it. A put reaches the place by
U1 K4 (the face row's link resolved by the holder of its place, the session's lock not held): the
frame header written with the next SN where no frame of the same channel is open, the Push encoded
once behind it, the buffer sent unless a batch window holds it. A refused datagram is held and
offered first at the next write, as the stage does today. The stage's lanes and records exist only
where \`transport-qos\` builds priorities whose order the lanes keep; the twin builds none.

### 3.5 Bytes of the end state

| part | wz end state (est.) | zenoh-pico |
|---|---:|---:|
| the face row's kind arms, the group's open, close and rejoin | 600 to 1,000 | 1,409 |
| the link: open from the plan, receive, send | 3,000 to 3,500 | 4,079 |
| the walk, the peer rows, JOIN, Close, KeepAlive, the lease | 4,500 to 5,500 | about 5,100 |
| the group's own send: the frame header, its SNs, the JOIN and KeepAlive writes | 500 to 800 | in \`lease.c\` and \`tx.c\` |
| D3's fact: a peer column of the remote rows, the departure's walk | 200 to 400 | in the shared tables |
| **sum** | **8,800 to 11,200** | **10,598** |

D3 (class G, 1,500 B) is behaviour the owner keeps, and zenoh-pico keeps the same fact: a
declaration's id together with the peer that declared it. Today wz keeps it beside the session's
tables, a tag per member written into the high half of every id the member declares and a vector of
the ids it holds, both in the member table. In the end state it is that fact in the member row: the
session's remote declaration rows keyed by face, peer row and id, the member's row their peer; a
member's departure retracts the rows its peer chain holds, as a lost face's are (MP11). Its cost is a
peer column and the departure's walk, shared with a link's peer, as zenoh-pico's is in its shared
tables; the sum above holds it.

### 3.6 Instructions of the end state

| cell | wz end state (est.) | zenoh-pico | ratio |
|---|---:|---:|---:|
| receive, a message | the read task's loop 80 to 150, one blocking \`recvfrom\` with its own-sender check 250 to 320, the receive half's own 80 to 120, the due compare 20 to 40, the walk 2,250 less the event glue 150 to 300: 2,400 to 2,850 | 3,531.9 | 0.68 to 0.81 |
| put | the door and the filter 600 to 700 (zenoh-pico's 636), the place held 30 to 50, the group's write (the key, the frame header and SN, the Push written once, the send) 1,300 to 1,450 (zenoh-pico's \`_z_write\` 1,670), \`main\` 162, the read thread 0 (P3): 2,100 to 2,350 | 2,554.8 | 0.82 to 0.92 |

## 4. Steps

"Twin" is the GROUP job's bytes (55,697 at \`def2719abe\`), each step's range its own. Ir is the
expected figure after the step, receive / put, from the fourth reading and MP0's rows; MP0 re-bases
them. The Ir column is what the step takes; the figures after each step follow the table. A step that waits on another lane's step names it; steps of other lanes that take part of the
excess are rows of their own (marked "theirs") and are not written here.

| step | change | bodies removed | twin (B) | Ir taken (recv / put) | prerequisite |
|---|---|---|---:|---|---|
| MP0 | read the arm at \`def2719abe\` (no code): P3, G4 and W8 are in | none | 0 | base: 4,808 / 2,450 to 2,700 (est.: the sixth reading 2,448.1 the low end) | none |
| **MP1** | the members read in admission order by one out-of-line cursor (\`MulticastDispatcher::next_in_arrival\`); \`member_rows\` counts by the table's own order | the arrival walk's copies: \`<FromFn as Iterator>::next\` 2,801, its inlined copies in \`Connectivity::declare\` (4,248) and \`CoopEngine::{closure#0}\` (3,055) | -5,000 to -8,000 | 0 / 0 | none |
| G1 to G5, U1 S2 (theirs) | the group a face row: its kind, its send place, one telling, one turn, the open in place | class A: \`GroupTable\`, \`GroupSlot\`, \`GroupPlace\`, \`seat_group\`, \`join_group\`'s seat, \`group_turn\`, \`put_on_groups\`, \`publish_to_groups\`, \`GROUPS_LEG\`, \`batch_groups\` | -11,000 to -11,600 | G2: 0 / 0 to -100 (the put leaves the session's lock) | U1 K3a; group-face's own order |
| **MP2** | a member row: the machine instance a state byte of the transport chart (U5-7), the row's columns as 3.1 says; the admission resolves the last datagram's row by one compare before the scan | \`session_duties\`' per-row resets (1,151), \`GroupPlace::build\`'s machines made in place (692), \`MulticastPeerPolicy\` and \`SessionFsmMulticastPolicy\` instances (350), the engine calls in \`depart\` and the JOIN arm | -2,500 to -3,500 | -10 to -40 / 0 | U5-7 (SCE ADR 0168 stage 1, transport-l2 TR6); G6 (one admission over \`PeerRx\`) |
| **MP3** | members told and walked through the group row's peer chain and the face plane's untold (U5-1 with MP1's cursor as its order) | \`MemberWatch\`, the rows' \`untold\` and \`gone\`, \`take_untold\`, \`first_untold\`, \`announced_member\`, \`multicast_peer_lost\`'s held departure, \`next_group_member\`, \`FaceLinkRow::of_group_member\` | -2,500 to -3,500 | 0 / 0 | U5-1's: group-face G1, U1 K3a |
| **MP4** | the walk hands each network message by a direct call to the face row's record hand, a range of the receive buffer; the group arms of \`IterationEvent\`, \`GatedEvents\` and the face's \`answering_asks\`, \`noting_members\`, \`dispatch\` closures go | the event glue in \`GroupStep::{closure#3}\` and \`GroupPlace\`, the group sinks of \`CoopEngine\` | -1,500 to -2,500 | -150 to -300 / 0 | U1 S1 (\`RecordHand\`), G4 |
| **MP5** | the read blocks in the group row's receive half on the read task; the session's bookkeeping, the beacon and the leases at the row's due only; no receive past a datagram (D10's intent on the one pump) | \`group_turn\`'s read, \`link_wait\`'s group arm, \`read_awaited\`, the pump's move | -500 to -1,500 | -1,800 to -2,100 / 0 (the read's layers, 2,558.5, less a blocking receive, a due compare and the loop's own) | U1 S1 with K3b's columns, G4; W1 for the Windows half |
| **MP6** | the put's groups leg is a face leg: the plain way's face leg reaches the group row through K4, no \`NotPlain\` for a session that holds a group | what G2 leaves of the groups' leg in \`put_through_filter\` and \`on_publish_legs\` | -300 to -800 | 0 / 0 to -100 (the second take and walk W8 leaves, if MP0 finds any) | G2, U1 K4, U1 P1 |
| **MP7** | one write into the batch (3.4): the send place's parts are the batch buffer, the SNs and one held datagram; the stage's lanes and records only under \`transport-qos\` | \`GroupTxStage\`, \`StageQueue\`, \`Lanes\`, the records and \`take_front\`, \`GroupTxCore\`'s closures, \`group_drive::shared\`, the three \`write_join\` beside the codec's | -3,500 to -4,000 | 0 / -150 to -300 (S2's lane push, the empty looks, one indirect call) | G2, U1 K4, U3 TL1a and TL1b |
| **MP8** | the link opened from one plan (U5-4): the locator parsed once at the config, the interfaces and the two sockets laid by the plan | \`open_group\`'s locator and interface lines, \`Plan::fill_unspecified\` 819, \`ipv6_groups\`, \`parse_multicast_locator\`, \`unicast_addresses_of_multicast_interfaces\` | -5,500 to -6,300 | 0 / 0 | U3 TL3, group-face G5 |
| **MP9** | a member's asks answered by the session's one Interest answer, the group's declarations the face row's told column (U5-2, U5-3) | class F: \`GroupKeyexprAnswers\`, \`answer_asks\`, \`ask_liveliness\`, \`GroupDeclarations::key\`, \`::retraction_key\` | -1,500 to -1,800 | 0 / 0 | group-face G3, entity-machine E1 |
| **MP10** | the JOIN read by one reader and written by one writer (U5-5) | \`JoinIn::read_into\`, \`TransportJoinView::decode\`, \`decode_join_patch\`, the last \`write_join\` | -300 to -500 | 0 / 0 | codec-forge F1 |
| **MP11** | D3 as zenoh-pico's fact in the member row: a member's subscriber, queryable, token and keyexpr declarations are the session's remote declaration rows keyed by face, peer row and id; one member's id never retracts another's, and a departed member's rows are retracted by its peer chain, as a lost face's are (U6-4). No tag in the high half of an id, no per-member vector, no \`departed\` list | \`MemberTags\`, \`MemberDeclarations\` (\`scope\`, \`scope_lent\`, \`retracted\`, \`MemberKeyexprs\`), \`MulticastDispatcher::member_scope\` 347, \`take_member_retractions\`, \`retire_member\`, the \`departed\` vector, \`multicast_rx::retract_departed\`, D3's 481 B in \`GroupStep::{closure#3}\`; kept: a peer column of the remote rows (the face row's peer already keys a link's) | -1,100 to -1,500 | 0 / 0 (a member's declare is no longer rewritten: tens of Ir a declaration, none a sample) | MP3 (a member is a peer row), U1 K3a (the face row's peer heads), U6-4 (a peer's declarations are rows of its remote declarations, a lost face's read off its peer rows) |

Ir after each step, in the order below. Receive: 4,808 at MP0; MP4 4,510 to 4,660; MP5 2,410
to 2,860; MP2 2,370 to 2,850 (0.67 to 0.81 of 3,531.9). Put: 2,450 to 2,700 at MP0; G2 2,350 to
2,700; MP6 2,250 to 2,700; MP7 2,100 to 2,550 (0.82 to 1.00 of 2,554.8; 3.6's bottom-up figure,
2,100 to 2,350, is the end of it). The put's upper end is at zenoh-pico's only if MP0 finds less of
the lane's rows in the tree than its tests say.

Sum of MP1 to MP11 with the rows marked theirs: -35,200 to -45,500 against the 45,099 needed;
the lower end leaves the twin's GROUP job at about 20,500, the upper at zenoh-pico's. What decides
the range is MP1 (how much of the 10,104 B of walk copies leaves with the cursor) and class A (how
much of the second table's lines group-face's G steps take). MP1 is read by main before the rest
are ordered.

Order: MP1 now. G1 to G5 and U1 S2 as group-face orders them; MP3 after G1; MP4 and MP5 with U1 S1;
MP6 and MP7 after G2 and K4; MP8 after U3 TL3 and G5; MP2's row half now and its machine half at
the SCE pin that compiles the chart (transport-l2 6.10);
MP9 after G3; MP10 with codec-forge F1; MP11 after MP3 and U6-4.
MP11 is done inside D5 of `api-one-body-per-job.md` section 3.4 (owner, 2026-12-07).

### 4.1 Tests that pin the behaviour

Every step keeps, and main runs at its tip:

- the group's conformance set: \`cargo test -p wz-capi-coop --features group,app-transport --lib
  tests::group\` (\`tests/group.rs\`, \`tests/host_group.rs\`, \`tests/group_stack.rs\`,
  \`tests/group_congested.rs\`), \`wz-capi-c\`'s \`tests/it\` \`group_roundtrip.rs\`, \`node_group.rs\`,
  \`multicast_endpoints.rs\`, \`wz-mcu-multicast-e2e\`'s host tests, and Layer M;
- the regions suite: \`python3 scripts/lib/z8_upstream_suite.py measure regions\`, 126 of 126;
- the order3 duplicate: the same with \`Z8_ONLY=scenario7::test_regions_scenario7_order3\` and
  \`Z8_REPEAT=250\`, every run passed (a sample delivered twice to one subscriber is the red);
- \`wz-session-core\`'s member table: \`the_members_are_read_in_the_order_they_came\`,
  \`members_report_the_table_through_a_zid_change_and_a_lease_evict\`,
  \`the_member_count_follows_every_admission_and_departure\` (\`multicast_dispatch\`), and the walk's
  \`a_group_frame_is_preceded_by_the_member_that_sent_it\`,
  \`a_multicast_frames_payload_is_a_range_of_the_datagram_it_arrived_in\` (\`multicast_rx\`).

Each step adds:

| step | new test | red when |
|---|---|---|
| MP1 | \`the_arrival_cursor_answers_the_least_admission_past_the_one_given\` (\`multicast_dispatch\`) | the cursor answers an admission at or before the one given, or the greatest past it |
| MP2 | a burst of one member then another resolves each datagram to its own row (a member's row reused after a Close is not the memo's) | the memo answers a row whose address is not the datagram's |
| MP3 | a listener with history is told the members in arrival order by one walk, a departure once | a second walk tells a member, or the join's events and the face plane both tell it |
| MP4 | a member's Push reaches the subscriber as a range of the receive buffer, with no event built | a record is copied, or reaches the registry through \`EventSink\` |
| MP5 | k datagrams of one member cost k receives and one turn of the bookkeeping (a counting receive half) | a receive finds none after a datagram, or the bookkeeping runs per datagram |
| MP6 | a put on a session holding a group is answered by the plain way, the session taken once | \`NotPlain\` is answered, or the session is taken twice |
| MP7 | a put whose socket keeps up writes its datagram from the batch buffer with no record; a refused one is held and leaves first at the next write | a record is written for a datagram sent at once, or a held datagram is overtaken |
| MP8 | an endpoint with no interface, as each preset reads it. zenoh's: the link joins and sends on the one interface the host names first for the group's family (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `zenoh_util::net::get_unicast_addresses_of_multicast_interfaces()`), pinned by `wz-runtime-posix`'s `multicast::tests::the_plan_of_an_endpoint_with_no_interface_joins_and_sends_on_the_hosts_interface`. zenoh-pico's: the endpoint to listen on is refused, its multicast link taking a group only with `iface` (`vendor/zenoh-pico/src/link/multicast/udp.c` @ `if (iface == NULL) {`) and its listen holding no unicast UDP link, whose last arm answers `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_listen_link(`), pinned by `wz-capi-pico`'s `session::read_open_tests::a_group_to_listen_on_that_names_no_interface_is_refused_as_pico_refuses_it` | the zenoh plan's interfaces differ from the one the host names, or the pico door opens a group to listen on that names no interface, or answers it with another code |
| MP9 | U5-2's and U5-3's (\`u456\` 2.3) | as there |
| MP10 | a JOIN with a patch is read to the same member by every arm | the patch reader and the decoder disagree |
| MP11 | two members declare a subscriber under one id: two remote rows, one per peer row; one member's undeclaration leaves the other's; a member's departure retracts its rows once (\`two_members_one_id_stay_two_declarations\`, \`a_departed_member_retracts_kind_by_kind_in_id_order\`, \`a_departed_member_retracts_its_keyexprs_under_its_tag\` moved onto the rows). It closes D5.5's two rows of d7 section 9 (\`MemberDeclarations::held\` and the \`departed\` table): the storage they name goes with it, so D5.5 does not fold them first | the rows are keyed by id alone, a departure leaves a row or retracts one twice, or \`MemberDeclarations\` or \`departed\` is still in the tree |

## 5. Interlocks

| lane, step | seam | how this note takes it |
|---|---|---|
| U1 K3a, K4, P1, S1, S2 | the face row, the send that resolves the row's link, the one pump | prerequisites of MP3 to MP7; no step here writes them |
| U3 G1, G2 (landed), TL1a, TL1b, TL3 | the group's link type, the link in its row, the open from a plan | MP7 waits on TL1, MP8 on TL3 |
| U5-1 to U5-7 | the group's end state | MP3 is U5-1 with MP1's cursor as its order, MP8 U5-4, MP9 U5-2 and U5-3, MP10 U5-5, MP2 U5-7 with the row's columns; U5-6 is MP4 and MP5 |
| group-face G1 to G6 | the group as a face row | prerequisites; G6's admission is MP2's base |
| Windows W1, W3, W5 | the own datagram before the session; the group's send not under the session's lock; the completion port | MP5's Windows half is W1 and W5; W3 is MP6 and MP7's lock order |
| \`ir-multicast.md\` T1 to T4, D7 to D10, P1 to P3, W8, G1 to G4 | the lane's rows | MP0 reads which are in; MP5 is D10 on the one pump, MP7 T3 made the only form |

## 6. What this note does not claim

- Nothing here was built or measured. Every body figure is the explain at \`def2719abe\`; every Ir
  figure is the fourth reading's attribution or an estimate from it, to be re-based by MP0.
- That MP1's range holds: the cursor's callers keep their own mapping of a row to a member, and how
  much of the 10,104 B of walk lines that mapping is decides it.
- That the end state is under zenoh-pico's bytes at every point of its range: its upper end, 11,200,
  is above by 600, and the range is decided by MP1, class A and MP8, which main reads in turn.
