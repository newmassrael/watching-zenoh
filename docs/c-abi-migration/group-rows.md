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

## 6. What the code already holds as rows, read at `97138af779` (the order R1 and R2 take)

Read before any edit; nothing below is built. Line numbers are of `97138af779`.

1. **The places exist.** A group's face place is a registry place (`Core::join_groups`,
   `crates/wz-capi-coop/src/engine.rs` @ `let Ok(held) = self.session.registry.add_face(id) else {`),
   and the face table is sized by the registry's places (`engine.rs` @
   `let places = lent.registry.face_places();`), reserved rows wherever `group` is built
   (`engine/transport.rs` @ `type FacePlaceRows<F, D> = wz_runtime_coop::faces::ReservedRows<F, D>;`).
   So the group's row of the face table is already there and stays vacant; the group itself lies
   in `TransportState::groups: Vec<T::Group>` (`crates/wz-runtime-coop/src/transport/state.rs`
   @ `pub groups: Vec<T::Group>,`), found by `GroupFace::at` where a place is needed.
2. **The direct form's read table already holds the group as a row with its kind as data.**
   `DirectSlot` (`engine/direct.rs` @ `pub(super) struct DirectSlot<`) carries
   `group: Option<GroupPump<..>>` beside the link's `pump`, and `DirectFace` marks the row
   `holds_group` beside `holds_face` (`DirectFaces::group_rows`, `hold_face`). What is two is
   the walk: `step_groups` walks `group_rows()` (`step_group_row`, `step_group`,
   `read_awaited`, `groups_stay_in_run`, `step_groups_in_run`) beside the read's walk of
   `walked()` through `face_turn`. Both measured cases are this form (`os-host` gives value
   locks, so no `wz_round`); the work form (`wz_round`) steps the group as a task of its own
   (`GroupFace::join` with `try_spawn_multicast_session_seeded`) and must keep compiling.
3. **What a group row in the face table meets.** Every walk of the face table reads a row as a
   link: `poll_links` steps every place through `TransportState::face_step`
   (`engine.rs` @ `for at in (0..self.transport.links.places()).rev() {`), which reads the
   row's `link` and gives its `life` an input (`LinkSupervisor::read_face`); `faces_full`
   counts `links.held()` against `max_faces`; `links_settle` reads each `life.phase()`;
   `keep_dial_only` at the close takes every row but the dial role's. A group row put there
   with `Link::Idle` and an unopened life is read as a taken face that never came up, so each of
   these must answer the row by its kind: skip it in `poll_face` and `links_settle`, leave it
   out of `held()` for `faces_full`, and drop it where the close stops the groups today
   (`engine.rs` @ `self.transport.groups.clear();`), before the tables its handles name.
4. **The sites that read `transport.groups`** (51 at `97138af779`): `engine.rs` 6382, 7033,
   7126, 7155, 7172, 7201-7287 (`poll_groups`, indexed by the Vec's position, which is the
   config's row: `EndpointAt::Group(row)` and `rejoin_group_at` read it), 7497, 7612-7619,
   8186, 8279, 9031, 9590, 9616, 10144, 10195, 11033, 11061, 11590, 11775-11855, 13533, 13827,
   14357; `engine/direct.rs` 2572, 3027, 3223, 3328, 3470, 3637, 4770, 4797; `engine/told.rs` 71,
   92 (`First::Group(at)`, a Vec position), 114, 147, 175; `engine/transport.rs` 67, 74;
   runtime-coop `transport/state.rs` 412, 428, 598-616, 917-970. A row-held group is reached by
   its place, so the config's row must be a column of the group (`GroupFace` keeps the
   `GroupJoin`, not its row) before the Vec goes.

The order this sets:

- R1a (runtime-coop): `FaceRecord` gets, under `group`, `type Group: GroupRecord` and
  `fn group(&self) -> Option<&Self::Group>`; `TransportState`'s group walks (`took_input`,
  `holds_input`, `groups_due_ms`, `unwaited`, the input waits, `stop_groups`, the query
  walks) read the rows' column; `groups` and `add_group` go. A row the supervisor reads as a
  link answers `group().is_some()` and is passed over by `read_face`.
- R1b (capi-coop): `Face` gets the column (`group: Option<GroupFace<SinkOf<L>, C>>` where
  `group` is built, nothing otherwise: the client's row is unchanged), written by
  `Face::make_in`'s every-field list; `join_groups` fills the vacant place with a group row;
  the 51 sites read rows; `poll_face`, `links_settle`, `faces_full` and the close answer the
  kind. Expected: client 0 B; twin about 0 B of text, RAM up by the column in every face row
  (stated per row at the step).
- R2 (direct form first): the read's one walk of `walked()` turns a `holds_group` row through
  the group's step where it turns a link row through `face_turn`; `step_groups`,
  `step_group_row`, `groups_stay_in_run`, `step_groups_in_run` and `read_groups` go, and
  `read_awaited` becomes the row's turn's wait. The work form's group task then becomes the
  row's task as a link's is (`spawn_link`), which deletes `GroupRun` and `GroupPlace` there.
- R3, R4 as section 5.

## 7. The member table as the session's own: who writes it where, under what

`1b360d8421` deleted the face's copy of the members (`MemberRows`) and read the dispatcher itself,
but in the direct form the walk held the dispatcher by `&mut` across every record it hands out
(the record's callback, the delivery that takes a member's change out, another thread under the
session's lock the hand-out lets go of), so a read there aliased a live exclusive borrow. The
ruling (coordinator, 2026-11-29): remove the exclusive borrow from the hand-out. Written at
`933a9ee1bf`, `143482c030`, `decea544ee`:

1. **One table, one place.** The group's dispatcher is its member table and lies in a
   `TablePlace` (`crates/wz-session-core/src/multicast_dispatch.rs` @ `pub struct TablePlace<`),
   counted (`Rc`) by the group's face and by what steps its session: the direct form's place
   (`GroupPlace::table`), the work form's task (`multicast_session_task_over`). Each join's face
   takes the place over from the join before (`Core::group_joining` @ `members: self`), so the
   table is built at the group's first session and renewed for each after
   (`TablePlace::prepare`, `MulticastDispatcher::renew`), its rows and their untold changes
   kept, in both forms. No holder keeps a `&mut` of the table: each reaches it through the
   place's own raw cell (`UnsafeCell`).
2. **The walk holds it shared.** The stepper holds a `TableRef` (`@ pub struct TableRef<`):
   `get()` is a shared reference, and every walk of a datagram (`multicast_rx`, the owned and
   the lent forms, the fragment ingests) reads the table through it. What the walk writes for
   each record is in cells: a member's gates, its heard instant, its lease and patch level are
   `PeerRx`'s words (`WordCell`: a cell in the group's dispatcher, which is judged under the
   session's lock), a member's declarations are a `RefCell` borrowed for the frame
   (`PeerSlot::member`), and the admission stamp, the gone mark and the untold changes are cells
   (`PeerSlot::admitted`, `gone`, `untold`).
3. **Rows change between hand-outs only.** `TableRef::exclusive` is `unsafe` and borrows the
   handle mutably, so no shared reference made through the handle is live beside it (the
   compiler checks that); its contract is that no hand-out is made while its result is used.
   Every change of the rows is made so, before the record that caused it is handed out: a JOIN
   admits (`ingest_join_qos`), refuses (`turn_away_at_capacity`, `note_incompatible_join`) or
   drops a member (`drop_by_src_evicting`) and only then is the arrival or departure handed; a
   Close and each lapsed member (`sweep_one`, one member a call) are let go of and only then
   handed; a departed member's declarations are taken out (`take_departed`,
   `take_member_retractions`) and only then their retractions handed; the session's start, stop
   and loss (`create`, `stop`, `notify_link_lost`) and the lease re-arm (`take_lapse_rearm`)
   are made where nothing is being handed.
4. **Readers read under the session's lock.** `TablePlace::read` answers a shared reference;
   the face reads through it only under the session's lock and lets it go before the lock
   (`GroupFace::table`: `member_count`, `member_zid_from`, `member_snapshots`, `member_rows`,
   `member_row`, `announced_member_row`, `first_untold`, `take_untold`), and writes nothing
   but cells (`take_untold` moves a member's untold changes and gone mark).
   - Direct form: the step holds the session's lock whenever it changes the rows (the group's
     sink takes it at its making and lets it go only while a record is handed out,
     `DirectSink::let_go`), and the place is built and left under it. A reader during a
     hand-out (the callback on the step's thread, or another thread that took the lock the
     hand-out let go of) holds a shared reference beside the walk's shared reference, and the
     lock orders every cell write against it across threads.
   - Work form: the group's task runs in `Core::run_tasks_at`, which holds the session's state
     whole, so no face is read while a task steps, and the task's handle is a raw place, so no
     borrow of it is held across the task's yields while the face reads.
5. **Tests.** `multicast_rx` `held_table_tests`: a callback the walk hands a member's arrival
   to reads the table and finds the member
   (`a_callback_reading_the_table_during_a_hand_out_sees_the_admitted_member`), and a second
   thread that reads under the lock the walk lets go of while it hands the arrival out finds it
   too (`a_second_thread_reading_under_the_lock_during_a_hand_out_sees_the_admitted_member`);
   `engine::group` `place_tests::a_sink_reading_the_table_during_a_hand_out_sees_the_admitted_member`
   is the same read through the direct form's place, and
   `a_places_member_table_keeps_a_departure_across_its_sessions` the table across two joins.

The due: no face of the work form is lent a row's due word (the links' halves are made with
`due: None` outside the direct form, `TransportState::place_actions`), and the read waits on the
tasks' own timers, so the group's task publishing its due (`GroupShared::publish_due`) is that
form's way for every face; it moves to a lent word with the links' when that form lends them one.
