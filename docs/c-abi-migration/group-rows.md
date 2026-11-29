# A group is a face row: zenoh-pico's multicast transport read, and the replacement (group-rows)

Lane twin-sessions, after `1a2d074644`. The owner's ruling (`twin-budget.md` section 3.0, L3): one
session, every face a row, the kind is data. The group of the API twin is still a second session
beside the first; this document reads zenoh-pico's multicast transport to the line, names what of
wz's group is the same structure and what is a copy of the session's plumbing, and sets the target
bytes the replacement is judged by. Nothing here is measured by this lane; bytes are main's explain
of `c43e2423de` for `pico-api-coop-nostd` (whole-body bytes summed over areas) and the zenoh-pico
bodies of the same reading.

## 1. zenoh-pico: one transport common, one peer common, one session handler

| what | where (`vendor/zenoh-pico`) | bytes |
|---|---|---:|
| the transport a session holds, unicast or multicast, over ONE common part | `include/zenoh-pico/transport/transport.h` @ `typedef struct _z_transport_multicast_t {` (`_z_transport_common_t _common;` first, as in `_z_transport_unicast_t`) | - |
| a member: the unicast peer's common part plus address, SN ring and lease | `include/zenoh-pico/transport/transport.h` @ `} _z_transport_peer_multicast_t;` (`_z_transport_peer_common_t common;` first) | - |
| create: the common part's buffers, SNs, lease, link; an empty peer list | `src/transport/multicast/transport.c` @ `z_result_t _z_multicast_transport_create(` | 593 |
| open: one JOIN made and sent; no member is waited for | `src/transport/multicast/transport.c` @ `z_result_t _z_multicast_open_peer(` | 438 |
| JOIN made / encoded / decoded / copied | `_z_t_msg_make_join`, `_z_join_encode`, `_z_join_decode`(+`_ext`), `_z_t_msg_copy_join` | 443 + 659 + 682 + 178 |
| receive: one switch on the transport message's MID | `src/transport/multicast/rx.c` @ `switch (_Z_MID(t_msg->_header)) {` | 3,031 (with frame, fragment and join inlined) |
| a Frame: the member's SN gate, then each network message handed to the SESSION's handler, the same call unicast makes | `src/transport/multicast/rx.c` @ `_z_handle_network_message(&ztm->_common, &curr_nmsg, &entry->common)`; unicast: `src/transport/unicast/rx.c` @ `_z_handle_network_message(&ztu->_common, &curr_nmsg, &peer->common)` | in 3,031 |
| a JOIN: a new member is a pushed peer entry (zid, whatami, SN ring, lease, fragment buffers), an old one has its SNs and lease renewed | `src/transport/multicast/rx.c` @ `static z_result_t _z_multicast_handle_join_inner(` | in 3,031 |
| lease and beacon: tasks on the transport, the members' lease swept, a JOIN every interval | `src/transport/multicast/lease.c` @ `_z_fut_fn_result_t _zp_multicast_lease_task_fn(`, `_zp_multicast_send_join`, `_zp_multicast_keep_alive_task_fn`, `_zp_multicast_send_join_task_fn`, `_zp_multicast_failed_result` | 662 + 276 + 365 + 245 + 183 |
| read: the datagram into the common buffer, its source kept | `src/transport/multicast/read.c` @ `_zp_multicast_read`, `_zp_multicast_process_messages`, `_zp_multicast_read_task_fn`; `rx.c` @ `_z_multicast_recv_zbuf`, `_z_multicast_recv_t_msg`, `_z_multicast_update_rx_buffer` | 207 + 280 + 197 + 263 + 154 + 177 |
| the UDP multicast link (L0) | `_z_listen_udp_multicast`, `_z_open_udp_multicast`, `_z_read_udp_multicast`, `_z_new_link_udp_multicast`, `_z_close_udp_multicast`, `_z_endpoint_udp_multicast_valid` | 1,454 + 575 + 353 + 337 + 288 + 162 |

Listed: 12,202 B (the `_z_sync_group_*` bodies of the same list are zenoh-pico's thread sync
groups, not multicast, and are left out), of which 3,169 are the link. What zenoh-pico has NOT got for
multicast: a second session, a second receive walk past the MID switch, a second sink, a second
transmit path (it sends through `_send_f` over the common part's write buffer), a second set of
tables, a second wait. Declarations, queries and replies reach a group's members through the
session's one handler and one send.

## 2. wz: the group's bodies, and what each copies

| wz body (explain of `c43e2423de`) | bytes | what it is, read at the code | its counterpart in the one session |
|---|---:|---|---|
| `Core::join_group` (both forms, `GroupFace::join`, `group_joining` inlined) | 16,963 | `crates/wz-capi-coop/src/engine.rs` @ `fn join_group(`: a face id and tables (`registry.add_face`), a stack open (`transport.open_group`), params, a generation, a pace of its own (`ClockPace`/`SessionPace`), a `GroupFace` with its own stage (`GroupStage`), replies (`GroupReplies`), cells (`JoinCells`), announced list, filters, seat and waits | a face row opened by the session's open path: `Face { id, link, life, replay, facts, untold, .. }` (`engine.rs` @ `struct Face<C: ClockSource`) |
| `GroupRun::step` `{closure#2}` + `step` | 14,243 + 2,171 | `crates/wz-capi-coop/src/engine/group.rs` @ `impl<T: GroupTransport> GroupRun<T>`: stop, carrier, held frame, beacon, the read loop over `dispatch_multicast_inbound_kept`, sweep | the face turn of a link row; the datagram arm is the one walk (one sink since MC5d, one fragment stage since `1a2d074644`) |
| `GroupPlace::build`, `GroupPlace::leave` | 1,047 + 1,069 | the group's `MulticastDispatcher` placed and its `GroupRun` seeded; a leave's last step | the row's open and close |
| `step_group_row`, `step_group`, `step_groups_in_run`, `poll_groups` (both), `read_awaited` | 1,602 + 560 + 363 + - + 570 | `engine/direct.rs` @ `fn step_group_row(`: a read slot table of the groups' own beside the links' | `wait_on_faces` / `face_turn` over every row |
| `TellGroups::announce_to_groups`, `retract_from_groups`, `Core::announce_row_to_groups`, `put_plain_groups_leg`, `publish_to_groups_on` | 1,058 + 894 + 597 + 550 + 173 | `engine/transport.rs` @ `fn announce_to_groups(`: a second fan-out of every declaration, retraction and put | the face loop of `announce` / `retract_at` / the put's legs, a group row answered by its kind |
| `hand_lent_declare` over `FaceSink<.., MulticastReplySink>`, `drain_declare_replies` (two instances), `drain_query_replies`, `send_reply_parts`, `RecordsLent<..MulticastReplySink>` | 2,326 + 1,547 + 978 + 384 + 1,228 + 406 | the reply path instantiated a second time over the group's reply sink | the face's drain over the face's route |
| `GroupTx::send_within`, `GroupTxStage::push_encoded`, `Inner::write_join`, `admit_reply`, `advertised` | 1,119 + 356 + 1,407 + 503 + 288 | the group's stage: framing, numbering, JOIN writing | the face's `TxRoute` (one transmit walk since MC4c) with the JOIN as a message of the transport |
| `next_group_member` | 415 | members listed off the group's dispatcher | the face's peer rows |

Listed: 52,817 B of wz bodies against zenoh-pico's 12,202 (the coordinator's reading of the
case: the feature adds +79 KB). The members' table itself (`MulticastDispatcher`'s peer rows: zid,
SN ring per channel, lease, member column) is zenoh-pico's `_z_transport_peer_multicast_t` list and
stays, as data of the group's face row.

## 3. The replacement

A group join opens one more face row through the session's one open path; the row's kind is data.

1. **The row.** `Face` holds the transport kind as a column: `Link` (today's `life`, `replay`,
   handshake facts) or `Group` (the members' table, the JOIN beacon's and the sweep's due times,
   the group's parameters). The group's datagram link is already a link of the closed set
   (`ClosedSet<GroupDriver<..>>` in the twin's `IpLinks`, MC4a to MC4c), so `link` is the row's
   link for both kinds. Without `group` the column has one variant and no tag: the client's row is
   unchanged. `join_group` becomes: resolve the endpoint, open the link, place the row, send the
   first JOIN (zenoh-pico's `_z_multicast_open_peer`: no member is waited for).
2. **The turn.** `face_turn` reads a group row's datagram through the one walk with the member's
   column (already the case inside `GroupRun::step`); the stop, carrier loss, beacon and sweep are
   the row's due times read by the one wait. `GroupPlace`, `GroupRun`, `step_group*`,
   `poll_groups`, `read_awaited` and the groups' read-slot table are deleted.
3. **The transmit.** A group row is a destination of the one fan-out: `announce`, `retract_at` and
   the put's legs loop over every row, and a group row's `TxRoute` writes the group's frames; the
   JOIN is a transport message the route writes. `TellGroups`, `announce_row_to_groups`,
   `put_plain_groups_leg`, `publish_to_groups_on` and `GroupTxStage`'s second framing are deleted.
4. **The replies.** A member's query is answered through the face's drain over the row's route;
   `MulticastReplySink` and its second instances of the drains go.

The concurrency rule of section 3.0 holds: the members' table is the row's data; what changes per
datagram (the source, the stop) is the read's context.

## 4. Targets, fixed before the measure

| case | today (`c43e2423de`) | target at the finished replacement |
|---|---|---|
| `pico-client-coop-nostd` | no `group` | 0 B (no case may grow); the row's kind column has no tag without `group` |
| `pico-api-coop-nostd` | wz group bodies listed above 52,817 B | the multicast step at or under zenoh-pico's 11,244 B (`twin-budget.md` ruling 2); first ratchet: the listed wz group bodies at or under 2 x 12,202 = 24,404 B, i.e. at least -28,400 B on the case |
| receive Ir | | not above today's for a link's Frame and for a member's Frame |
| RAM | | the row grows by the group column's size where `group` is built; stated per slot at the row step |

Intermediate commits may grow; the judgement is at the step that deletes the last old body, and no
old path is left beside the new (`twin-sessions.md` section 6 rule).

## 5. Steps, each one compiling commit

- R1 the row's kind column and the group opened through the session's open path (`join_group` to
  the row); `GroupFace`'s data into the column.
- R2 the group row's turn in `face_turn` and the one wait; delete `GroupPlace`, `GroupRun`,
  `step_group*`, `poll_groups`, `read_awaited`.
- R3 the one fan-out over rows; delete `TellGroups`, `announce_row_to_groups`,
  `put_plain_groups_leg`, `publish_to_groups_on`, the stage's second framing.
- R4 the replies through the face's drain; delete `MulticastReplySink`'s instances. Measure here.

Each step names its deterministic test in `twin-sessions.md` section 7 and the bytes it expects.
