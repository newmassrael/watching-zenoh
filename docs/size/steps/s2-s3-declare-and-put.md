# S2 and S3: one writer of the declarations, one walk of a put

The two larger steps of `docs/size/readings/session-job-closure.md` read by part, the way `docs/size/steps/s1-link-life-owner.md`
read S1, with the functions other lanes change in the same files mapped, so each step is ordered
after the lane it meets.

## 1. Method

- Peer image (`pico-peer-coop`), `size_ledger_gate.py --explain pico-peer-coop --lines .` at
  b8e1c846cb, measured on the build fleet: the log `docs/size/steps/s1-link-life-owner.md` read.
- Both sides: the bytes of lines in the `session`, `unicast` and `tasks` jobs, each line given
  to the function that defines it (zenoh-pico's by the function around the line in its source at
  the pinned release), so every inlined copy is counted where its source is.
- A unit is a set of files and function names, the same rules for both sides; a reading within a
  few hundred bytes, not a measurement.

## 2. The units

| unit | wz e/c/port | wz | pico | gap |
|---|---|---:|---:|---:|
| own declarations: the key step, the tables' rows, the write filters, telling the links | 7,294/14,028/1,043 | 22,365 | 10,290 | +12,075 |
| the peers' declarations and the link-up retelling (`declare/remote`, `wireexpr_resolve`, `peer_tables`, `engine/replay.rs` 1,853) | 1,853/3,434/0 | 5,287 | 4,029 | +1,258 |
| a put sent: decide, place, send (`engine.rs` put functions, `pinned`, `room_wait`, `send_place`, `transport_tx`, `chain_staging`, `chunks`, `encoding_hint`, `sample`) | 7,009/10,029/0 | 17,052 | 6,350 | +10,702 |
| the receive: frames in, dispatch, fragments, delivery to subscribers | 124/6,846/9 | 6,979 | 6,227 | +752 |

(e: the C ABI engine; c: the session core; port: `wz-capi-port`.)

- The receive is within 12% of zenoh-pico's: the gap `docs/size/readings/session-job-closure.md` gave "S3 with the
  receive" is the send's. No step is planned for the receive.
- Features only wz has, read from `docs/size/readings/session-job-closure.md`'s table: write-filter plans and
  verdicts and the key announce and retire policies, about 2,100 B of the declarations; lent
  pushes and encoding hints, about 1,100 B of the put.

## 3. S2: one writer of the declarations

### 3.1 What is two

A declaration is decided in the engine (`EngineParts::declare_row` 1,266 B, `declare_filtered`
457, `declare_on` 360, `Declarations::name_key` 390, `declare_own_key` 289, `remove_row` 291:
`trait Declarations` has one implementation) over the core's tables (`SessionTables`
10,937 B: `declare_entity_on` 535, `admit_key` 444, `Declaring::admit_if` 426,
`undeclare_retracted` 427), and its peers are told it on three paths:

1. at the declaration, by the engine's legs under the session's take (`Legs`, `fan_out`);
2. at a link's coming up, by the engine's replay of its lists (`engine/replay.rs`, over the
   core's `ReplayCursor`);
3. where the faces share the send lock and a link has no room, by the keep of changes the
   nr-tests lane adds (`engine/kept.rs`: `Keeping`, `KeptChanges::delta`).

zenoh-pico registers the declaration and sends it in one call
(`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t res = _z_send_declare(_Z_RC_IN_VAL(zn), &n_msg);`),
and tells a new peer what it holds by walking its tables
(`vendor/zenoh-pico/src/session/interest.c` @ `static z_result_t _z_interest_send_decl_subscriber(_z_session_t *zn, uint32_t interest_id, void *peer,`).

### 3.2 The target: the table is the state, one writer tells the difference

- **Row state.** Each declaration row of the core's `SessionTables` (key expressions,
  subscribers and liveliness subscribers' Interests, write filters' Interests, queryables,
  tokens) carries a `told` set: the faces whose peer holds the row, one bit per face place, a
  single bit in a build of one face. What a face is owed is the difference of the row standing
  (and its link restriction admitting the face) and `told`. A row taken out while `told` is not
  empty stays in its slot as a retraction owed, and frees the slot once `told` is empty. The
  table keeps one `owes` set of the faces with any difference, so the writer walks only those.
- **The one writer.** `SessionTables::write_owed(at, sink)` in the core: for face `at`, the
  rows in the replay's order (key expressions first, as `engine/replay.rs` orders them), each
  difference encoded as one `wz_session_control::Change` into the sink, `told` moved only for a
  change the sink took; a sink with no room ends the walk and leaves the face in `owes`. It is
  level-triggered: it reads what is, not a log of what happened, so a declaration and its
  retraction made while a link has no room cost that link nothing.
- **Its callers.** The engine calls it where a face may take more: as a take of the session is
  let go (where `write_kept` is today), when a link comes up (after `forget_told(at)` empties
  the face's bits, which is the whole replay), and at a paced replay's turn (with a budget). A
  declaration writes its row and moves `owes`; it sends nothing itself.

### 3.3 Steps

| step | the structure | functions it changes | estimate (peer) | after |
|---|---|---|---:|---|
| S2-0 | the told bits and `write_owed` for the send lock's build: the nr-tests lane's level-triggered redesign, built at this entry point | the nr-tests lane's `Legs`, `Told`, `planned_*`, `write_kept*`, `engine/kept.rs`, `copied.rs` | that lane's | (a1) of that lane |
| S2-1 | every declaration told through the writer: no legs at the declaration | `declare_row`, `remove_row`, `undeclare_row_as`, `let_go_of_rows`, `fan_out`, `ControlMsg::send_to` | -1,000 to -2,000 | S2-0; c1ccres and redc1cc (`declare_row`, `let_go_of_rows`, `declare_entity_on`, `declare_listener_on`, `put_entity`) |
| S2-2 | a link's coming up is the writer from an empty `told`: the replay's walk of the lists goes, its cursor kept for the pace alone | `engine/replay.rs` (`Replays`, `TransferWalk`, `tell_faces_again`) | -800 to -1,500 | S2-1 |
| S2-3 | the declaration's step in the core: `SessionTables::declare(order)` makes the key step, the admission and the row in one body; `trait Declarations` and its one implementation go, the engine handing the order over | `Declarations::*`, `declare_on`, `declare_filtered`, `declare_entity`, `name_key`, `declare_own_key`, `acquire_keyexpr_on`; `OwnKeyStep` | -1,500 to -3,000 | opcost and hostcpu (`publish_verdicts`, `verdict_inputs`, `filter_verdicts.rs`) |
| S2-4 | the told writer in one step: the core writes what a face is owed through one sink (`SessionTables::write_owed(at, sink)`), the turn's budget and the transfer's end with it, so the engine's `tell_owed` keeps the face's wire alone and its copies for each form, with `write_owed`, `next_owed` and `first_gone` inlined into each, become one body; `settle_owed`, `owe_retraction`, `tell_again` and `hold_told_slot` share one walk of a row's slot. Pays the told writer's growth on C1cs (2a232b66c6 to 5dd31e1361: api +9,569, nostd +7,717 in these bodies) | `Replays::tell_owed`, `tell_owed_faces`; `Session::tell_owed_before`, `tell_owed_after`, `write_told`; `SessionTables::settle_owed`, `owe_retraction`, `tell_again`, `hold_told_slot` | -2,500 to -4,500 | S2-2 |

Tests that read it: wz-session-core `session_tables` and `replay_cursor`; wz-capi-coop
`declared_put`, `entity_tables`, `decl_watch`, `link_interest`, `liveliness`,
`congestion`, `one_face`, `listen`, `group`; lanes: the two crates' suites, the C ABI
drop-in (Layer E), the pico upstream API tests on wz, routing three-node for a listening build.

### 3.4 For the nr-tests lane

The nr-tests lane's level-triggered redesign (rows that keep what each link was told and a debt
bit, one writer that compares and encodes when room comes) is S2's writer. Built once at the
core's entry point above, with the told set in the core's rows and the encoding as one
`Change`, it is S2-0, and S2-1 and S2-2 then only move the other two paths onto it; built in the
engine beside the kept log's place, S2 would move it again. So the recommendation is: the row
state in `wz_session_core::session_tables` rows (`told`, and the table's `owes`), the writer
`SessionTables::write_owed(at, sink)` in the core, the engine only its caller where a take is let
go.

## 4. S3: one walk of a put

### 4.1 What is three

A put is decided and fanned out by the engine (`EngineParts::put_leg` 1,577 B, `decide_put`
634, `fan_out_unheld` 582, `next_peer` 329, `leg_of` 271, `send_on_links` 258,
`link_params` 220, `LinkLeg::send_as` 193, the pinned calls 718, the room waits 593), placed by
the core (`SessionLinkActions::send_push_at` 431, `build_placed` 218, `route` 214,
`PlaceState::chain_from` 454, `push_within` 339, `resume_chain` 215) and sent by the core's
transport (`TxRoute::write` 263, `LinkWire::frame_room` 158, `lend_slot` 126, the lent staging
372). zenoh-pico builds the message once and sends it in one walk of its peers
(`vendor/zenoh-pico/src/net/primitives.c` @ `z_result_t _z_write(_z_session_t *zn, const _z_declared_keyexpr_t *keyexpr, _z_bytes_t *payload,`;
`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(_z_transport_common_t *ztc, const _z_network_message_t *n_msg,`).

### 4.2 Steps

| step | the structure | functions it changes | estimate (peer) | after |
|---|---|---|---:|---|
| S3-1 | one walk of the links for a put: the engine hands the core the put once, and the core's walk decides each link's leg, places and writes it, as `_z_send_n_msg` does | `decide_put`, `decide_alone`, `put_leg`, `leg_of`, `LinkLeg`, `fan_out_unheld`, `send_on_links`, `put_on_links`, `link_params`; `send_push_at`, `build_placed`, `route` | -2,000 to -4,000 | hostcpu (`put_on_links`, `put_legs`, `put_leg`, `put_prepared`, `send_prepared`, `put_on_faces`, `legs_unheld`, `fan_out_unheld`); opcost (the same, `ask_legs`); redc1cc (`put_on_links`, `put_on_faces`, `publish_*`); nr-tests (`until_room`, `waits_in_line`, `owed_first`) |
| S3-2 | one keeper of a frame's room per link: the send place, the transport's route and the link's place keep one record of the open frame | `PlaceState::chain_from`, `push_within`, `resume_chain`, `TxRoute::write`, `LinkWire::frame_room`, `lend_slot`, `LentStaging` | -1,000 to -2,000 | opcost (`send_place.rs` `push_within`, `push_whole`, `link_place.rs` `send_whole`, `tx_ring.rs`) |

S3-1 at the level of code (the function signatures, the bodies it changes and its tests):
`docs/size/steps/s3-1-one-put-record.md`.

Tests that read it: wz-session-core `send_place`, `transport_tx`, `session_actions`
(`bundle_tests`); wz-capi-coop `declared_put`, `congestion`, `group_congested`, `tx_pool`,
`tx_expiry`, `atomic_tx`, `compression`; lanes: the two crates' suites, Layer E, the pico
upstream API tests on wz, the put's speed rows of the MCU matrix.

### 4.3 S3-4: one thread on one link waits on its link

A send whose link has no room waits with nothing of the session held, so that the thread that
reads may take what it needs to answer its peer, and goes on by passes over the faces that had none
(`Session::passes_until_room`, `Session::on_dial_unheld`). A build of one thread whose only face is
the dial role's (`wz_dial_alone` without `threads`) has no such thread: nothing runs while the send
waits, whatever it holds, and the set of faces is one face. There the send keeps its face's place
and waits on that one link, within the same deadline, and the passes, the set and the line it stands
in are not built. The send's outcomes stay: a droppable message is dropped once its wait is spent, a
blocking one expires, a callback's send inside a read waits for nothing.

Estimate: 1,200 to 2,500 in the client, none elsewhere.

## 5. Order

Every S2 and S3 step meets a lane in flight, function by function (section 3.3 and 4.2), so none
starts before that lane lands; S2-0 is the nr-tests lane's own. The S1 steps that meet no lane
(`docs/size/steps/s1-link-life-owner.md` section 4) go first, then S2-1 to S2-3 and S3-1 to S3-2 as their lanes
land.
