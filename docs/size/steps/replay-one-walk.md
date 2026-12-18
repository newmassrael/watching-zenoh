# REPLAY: the rows a peer is told, against zenoh-pico's push and answer

Status: read, 2026-12-18, lane rx-deliver-1218 (lane RXD, its REPLAY part). Read from the line
table of main `40e52bfc6e` for `pico-api-coop-nostd`, `pico-client-coop-nostd` and
`pico-peer-coop` (zenoh-pico pin `6a881c21dad1`), the reports `docs/size/steps/sessions-map.md`
reads; every figure is a body's bytes over the image (whole bodies) unless it says "by line".
Since `40e52bfc` main changed `crates/wz-capi-coop/src/engine/group.rs` (the group's figures are as
of `40e52bfc`) and none of the other files read here. The experiment of section 5 is committed and
not measured by this lane. Every estimate says so.

The job is REPLAY of the sessions map: what the session tells a peer of the declarations that
stand, as the peer's link comes up and as a peer's Interest asks. In the area it is over by 1,623
(wz 7,778 in 27 bodies, zenoh-pico 6,155 in 33).

## 1. zenoh-pico: the same job

One function per kind walks a clone of that kind's list and sends each row through the
transport's one send, the peer named or every peer of a group
(`vendor/zenoh-pico/src/session/interest.c` @ `static z_result_t _z_interest_send_decl_subscriber(_z_session_t *zn, uint32_t interest_id, void *peer,`).
The push to a new peer and the answer to an Interest call the same four
(`vendor/zenoh-pico/src/session/interest.c` @ `z_result_t _z_interest_push_declarations_to_peer(_z_session_t *zn, void *peer) {`);
a group's member is answered by the same functions with no peer named
(`vendor/zenoh-pico/src/session/interest.c` @ `ret = _z_interest_send_decl_subscriber(zn, id, NULL, restr_key_opt);`).

| body | api | client, peer |
|---|---:|---:|
| `_z_interest_send_decl_queryable`, `_subscriber`, `_resource`, `_token` | 2,835 | 1,420 (subscriber, resource) |
| `_z_interest_process_interest` | 591 | 271 |
| `_z_interest_push_declarations_to_peer` | 251 | 78 |
| `_z_interest_send_declare_final` | 167 | 167 |
| total | 3,844 | 1,936 |

The send itself (`_z_send_n_msg`, 397) and the message makers (`_z_make_decl_*`) are bodies every
declaration shares and are not counted here.

## 2. wz: every body of the job

| case | wz | of it, the group's | of it, a declaration told as made | of it, the replay | zenoh-pico |
|---|---:|---:|---:|---:|---:|
| api | 9,641 (22) | 4,075 | 890 | 4,676 | 3,844 |
| client | 3,739 (7) | 0 | 653 | 3,086 | 1,936 |
| peer | 4,184 (10) | 0 | 633 | 3,551 | 1,936 |

- **The replay** (a face's link up, and the walk a change is told by in a build that tells at once,
  `wz_told_at_once`, which all three images are): `replay::at_once::tell_rows` (api 1,400, client
  1,504), `replay::send_change` (954, 785), `Replays::transfer` (475, 377), `at_once::send` (227,
  373), and the sends of a change (`OwedSend`, `GetSend`, `Answer` as `SendTo`, api 1,104).
- **A declaration told as made**: `at_once::declared` and `at_once::retracted` (api 890), which
  zenoh-pico does in the declaration itself (`_z_send_declare`), a body of DECL.
- **The group's**: `GroupNotes::answer_owed` 1,465, `Replays::tell_groups_declared` 1,171,
  `StageReplies as MemberReplies::offer` 1,033, `MemberAnswer::entity` 282, `Replays::tell_groups`
  101, `MemberAnswer::reply` 23, api only.

The tables' one walk of what a peer is told, `SessionTables::next_declared`
(`crates/wz-session-core/src/session_tables/told.rs` @ `pub fn next_declared<'t, X: OwedAs<'t>>(`),
is inlined into each of its callers: in api twice, `tell_rows` 479 B by line and `answer_owed`
290 (through `answer_interest`); in client and peer once (`tell_rows` 377, 377).

## 3. The structural cause

Two, and neither is the replay's own:

1. **A group is told by a second path.** zenoh-pico tells a group's member by the functions it tells
   a linked peer by, no peer named. wz answers a member's Interest by `answer_member` into the
   group's reply stage (`StageReplies`) and tells each group each new declaration by
   `tell_groups_declared`, beside the face's replay and its writer: 4,075 B in api against 0. This is
   the group's: `G0-L` deletes `tell_groups_declared` and `tell_groups` (a group told by the face's
   writers), `OL-8c` deletes `answer_owed`, and `StageReplies::offer` is in the told row of
   `docs/size/steps/group-one-face.md` (target 600 for that row). Not this lane's to replace.
2. **The walk is compiled once per caller.** `next_declared` takes what it asks of each row as
   closures, a type each, so each caller holds its own copy (api: 479 + 290). The same shape as
   CONN's reader (`docs/size/steps/conn-one-reader.md` section 3), but generic, so an out-of-line
   attribute alone does not share it.

The replay itself is one walk and one writer already, as zenoh-pico's is one walk per kind and one
send. What it holds that zenoh-pico does not (client, by line and body): the replay's turns at a
pace (`transfer` 377), the wait for a link's room inside the send (`at_once::send` 373, where
zenoh-pico's send blocks in the socket's write), and the session's own write filters' Interests
told again to a new peer (`SessionTables::interest` 126 in `tell_rows`). With them the client's
replay (3,086) is within about 400 B of zenoh-pico's 1,936 plus those three (2,812).

## 4. Target structure and what it deletes

| part | step (owner) | deletes | estimate, api |
|---|---|---|---:|
| the group's second path | `G0-L`, `OL-8c`, the told row of `group-one-face.md` (`group-one`) | `tell_groups_declared`, `tell_groups`, `answer_owed`, `StageReplies::offer` | theirs (G0-L -500 to -1,000) |
| the walk compiled per caller | `RXD-P1` (this lane), withdrawn by its measure (section 5) | the copy of `next_declared` in `answer_owed` | - |
| a new face told by the owed writer | `WP-5` | withdrawn: the images tell at once, where `tell_rows` already tells a new face and a change by one walk; the owed writer is built in none of them, and taking it in keeps what each face was told | - |
| the replay's send through the core's one send | `S2-R1` | withdrawn: in api `send_change` already calls `send_declare_entity_in` (441, out of line); in client and peer the send has one caller and is inlined once (77, 229 by line) | - |

RXD-P1: one body of the walk (`next_told` in `crates/wz-capi-coop/src/engine/replay.rs` on `rx-p1-1218`),
what it asks of each row handed as `&dyn Fn`, so `next_declared` is instantiated once; out of line
only where a session tells its faces at once and answers a group's member (`wz_told_at_once` and
`group`, the two callers of the api image), inlined into the one caller elsewhere, so client and
peer hold the same code. A diet, withdrawn by its measure (section 5).

## 5. Completion proof

| case | wz now | after the group's steps (theirs) | after RXD-P1 | zenoh-pico | left over, and what it is |
|---|---:|---:|---:|---:|---|
| api | 9,641 | about 5,566 plus what the face's writers gain | about 5,300 to 5,566 | 3,844 | the turns, the room's wait, the filters' Interests, the at-once tells (DECL's in zenoh-pico) |
| client | 3,739 | 3,739 | 3,739 | 1,936 | the same |
| peer | 4,184 | 4,184 | 4,184 | 1,936 | the same |

Experiment `103705c7e4` on `rx-p1-1218` (from origin/main `585b67887c`): the structure of section 4,
not measured by this lane. Checked: clippy `-D warnings` of `wz-capi-coop` in the default form,
`--features group` and `--features interest-answer`; the three tests of the Interest's answer
(`--features group,interest-answer`: `a_link_and_a_group_asked_the_same_interest_are_answered_the_same_rows_in_order`,
`a_link_and_a_member_answer_go_on_alike_past_rows_that_came_and_went`,
`a_member_answer_stops_at_a_refusal_and_goes_on_where_it_stopped`) passed. The two replay tests over
a loopback router (`every_form_of_the_replay_tells_the_new_peer_the_same_declarations_in_the_same_order`,
`the_replay_tells_a_key_expression_before_the_subscriber_that_names_it`) ended in the session's
open (`HandshakeEnded(Unanswered)`), before any replay, in both forms; their run on the parent
was refused to this lane and is the main session's to read.

The size verdict the coordinating session ran on `103705c7e4` against its parent: api +300, pdef
+316, nostd +32. The one body with its asks handed as values costs more than the second copy of
the walk it deletes, so no image is smaller; a diet lands only when no image grows, and RXD-P1 is
withdrawn. The api row of the share accepted in client and peer stays a losing row no step of
this lane reaches.

## 6. Steps

| step | what | kind | estimate |
|---|---|---|---|
| `RXD-P1` | the walk of what a peer is told one body (section 4) | withdrawn: api +300, pdef +316, nostd +32 (section 5) | - |
| `WP-5` | a new face told by the owed writer | withdrawn (section 4) | - |
| `S2-R1` | the replay's send through the core's one send | withdrawn (section 4) | - |

REPLAY's over beyond these is the group's second path, the group's lane's, and the replay's own
turns, room and filters' Interests, which zenoh-pico does not do.
