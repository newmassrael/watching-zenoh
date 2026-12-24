# The publish path against zenoh-pico's write

Status: in progress, 2026-12-22.

The put of the cooperative engine paired, job by job, with the zenoh-pico lines that do the same
job (section 1), the steps that took its doubled work out (section 3, landed) and the one
structure left unwritten, F1, the filter's state kept where zenoh-pico keeps it (section 4). The
code owns the put (`crates/wz-capi-coop/src/engine.rs`); the commits and the ledger own the step
records.

## 1. The path, line by line

Byte figures in the wz column are of the explain document of `pico-client-coop-nostd` of
2026-11-27 (schema 5, zenoh-pico pin `6a881c21dad1`).

| # | zenoh-pico | wz |
|--:|------------|----|
| 1 | the session is open: `vendor/zenoh-pico/src/api/api.c` @ `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&pub->_zn);` | the door's `is_closed`, then the take: `live_to_publish` (141), `live` (66), `LiveCore::drop` (11) |
| 2 | the filter, a state the declarations wrote: `vendor/zenoh-pico/src/api/api.c` @ `!_z_write_filter_active(&pub->_filter)` | `decide_put` under the take (inlined in `put_on_links`, again in `decide_alone` 481), the verdict cached by the peers' count (`write_filter_row_open` 304), the answer kept for the legs after (`Asked`) |
| 3 | the QoS byte: `vendor/zenoh-pico/src/net/primitives.c` @ `_z_qos_t qos = _z_n_qos_make(is_express, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK, priority);` | `push_metadata` (126) for a put with options; a `PushMetadata` of the QoS alone and a `SendAs` built in the planned arm and again in the plain arm; `face_send::droppable`; `plain_put_params` (241) once at the declare |
| 4 | the destination: `vendor/zenoh-pico/src/net/primitives.c` @ `if (_z_locality_allows_remote(allowed_destination)) {` | `put_on_links`'s `remote`, `decide_put`'s `allows_remote` |
| 5 | the key's wire form: `vendor/zenoh-pico/src/net/primitives.c` @ `_z_wireexpr_t wireexpr = _z_declared_keyexpr_alias_to_wire(keyexpr, zn);` | `named_at` in `leg_of` and again in `keep_plan`, `NamedKey::by_head` in the planned put, `NamedKey::under_or_whole` (169, shared), `key_on_link` (the identity without `shared-key-ids`) |
| 6 | the message value: `vendor/zenoh-pico/src/net/primitives.c` @ `_z_n_msg_make_push_put(&msg, &wireexpr, payload, encoding, qos, timestamp, attachment, reliability,` | none: `PushParts` and its form (`send_push_qos`) write from the parts |
| 7 | the transport: `vendor/zenoh-pico/src/transport/common/tx.c` @ `if (zn->_mode == Z_WHATAMI_CLIENT) {` | the dial face's hold (`direct::on_faces`), the walk of the up links (`send_on_links` 387: `up_wires_at`, the face's mark, `Pass::face_send`, `publish_through`) |
| 8 | the transmit lock: `vendor/zenoh-pico/src/transport/common/tx.c` @ `ret = _z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK);` | the face's send place (`hold_send`), the session's lock (row 1), the holder's mark (`SendingOn`) |
| 9 | the batch: `vendor/zenoh-pico/src/transport/common/tx.c` @ `bool batch_has_data = _z_transport_tx_batch_has_data(ztc);` and `vendor/zenoh-pico/src/transport/common/tx.c` @ `z_result_t ret = _z_network_message_encode(&ztc->_wbuf, n_msg);` | `dispatch_network_message_in` (1,715, every network message's), the writer of `send_push_at` (402), `write_push` (1,615), `write_plain_put` (42), the head's copy |
| 10 | the express flush: `vendor/zenoh-pico/src/transport/common/tx.c` @ `if (_z_transport_tx_get_express_status(n_msg)) {` | `flush_express` |
| 11 | the fragments: `vendor/zenoh-pico/src/transport/common/tx.c` @ `return _z_transport_tx_send_fragment(ztc, n_msg, reliability, sn, peers);` | the dispatch's chain (`transport-fragmentation`) |
| 12 | the session's own subscribers, off in the reference build: `vendor/zenoh-pico/src/net/primitives.c` @ `ret = _z_session_deliver_push_locally(zn, &keyexpr->_inner, payload, encoding, kind, qos, timestamp, attachment,` | `publish_to_subscribers`, off (`local-subscriber`) |
| 13 | none | wz's own: the answer (`Asked`, `FilteredPut`, `decide_alone`), the plan (`planned_put`, `keep_plan`, `send_epoch` read twice), the publish's run (`PublishRun`), the refusal of what the pico ABI cannot state (`StatementNotHonoured::of_publish`) |

## 2. What the case builds

The case builds no `threads` (`OTHER_THREADS` is a constant `false`, no `wz_round`), no
`listen`, `group`, `local-subscriber`, `shared-key-ids` or `transport-stats`. The engine is one
type, so `SessionEngine::put_plain_filtered` has no caller in the C ABI and is not linked. The
doors reach the put by two entries, `publish_filtered` (a publisher's put, with or without
options) and `publish_on_wire_all` (a session's put, and a publisher's bare put that is not
plain), and the put's one body takes the session apart for a put no leg held it for
(`decide_alone`).

## 3. The steps

S1 to S5 landed: the decision hands its leg the row's head and looks the row up through one body
(`filter_row`); the put's leg is made once and the plan takes the key that leg named; the send
epoch is read once; the links are asked how they name a key only with `shared-key-ids`; a plain
put's metadata and `SendAs` are made at one site. A plan is taken only for a put on its filter's
own key (`WriteFilterRow::planned_put`). The tests are `wz-capi-coop`'s `tests::plain_put`.

W-P1 landed: the publish statements (a set of links, a retry, the all-or-none form) are
`wz-session-core`'s feature `publish-statements`, on in its `default` and off in the zenoh-pico
graph. It is not a capability of `deploy/wz-config.toml`: the zenoh-pico ABI has no door that states
a set of links, a retry or the all-or-none form, so turning it on in a zenoh-pico build would change
nothing a program can reach, and there is no choice for a preset to make. It is a fact of the graph:
`wz-capi-core` and `wz-capi-c`, whose doors and faces state and honour them, name it (the tokio
runtime has it by the core's `default`); the zenoh-pico graph (`wz-capi-pico`, `wz-capi-coop`,
`wz-capi-port`, `wz-session-mcu`, `wz-runtime-coop`, every one without the core's defaults) leaves
it off; the tests of `wz-capi-port` and `wz-capi-coop` name it on a dev-dependency. Off, the fields
do not exist, so no caller can state what an engine would then ignore.

## 4. Not designed as a step

- **`decide_alone`'s copy of the decision** (481). An out-of-line decision would serve both, at a
  call and its return on every put; a leg run with no face for the put no leg held the session for
  still reaches the groups of a build that joins any. No form found removes the copy without a call
  on the put's path.
- **The filter's state where zenoh-pico keeps it** (F1). zenoh-pico's put reads a state its
  filter's callbacks wrote as the declarations arrived; wz asks a verdict cached by the peers'
  count under the take. Written where a declaration is dispatched, the state would make the put's
  filter a load, take `write_filter_row_open` off the put and leave `decide_alone` nothing but a
  put whose destination admits no peer: about -600 to -1,000. It moves a search onto the dispatch
  of a declaration, a receive, so it is judged on the receive arm before it is written.
- **The publication form's size worked out by a run of its writer** (`size_hint`, a put with
  options): the transport lane's.

### 4.1 F1 not written

F1 is left unwritten: it moves work onto the dispatch of a declaration a peer sends, a receive, and
the owner's rule is that a step raises no receive's instructions; whether that work stays off the
receive arm is a measurement this lane cannot make. The code adds a second reason to measure first:
the put's ask is already a compare when nothing was declared since
(`SessionTables::write_filter_row_open`: the verdict kept with the peers' write count,
`PeerDeclarations::written`, read again only when that count moved), so the put's instructions F1
would save are a load and a compare on a put after a declaration, while its cost is a walk of the
write filters, each key matched against the declared one, on every declaration that arrives. Its
bytes (`write_filter_row_open` off the put, `decide_alone` left only the put whose destination
admits no peer) are the reason to design it once the receive arm of a declaration is read.

## 5. A timestamp that names no clock

A put, a delete or a reply stamped by an id with no set byte is refused before a byte of it is
written: zenoh-pico's encoder refuses such an id and a zenoh peer cannot read one
(`wz_session_core::sample::names_a_clock`). It is a defect repaired, so its bytes are kept small and
not judged as a saving. Each refusal is asked in the form that came out smallest:

- a put keeps its id in sixteen bytes and reads them as one word (`TimestampZid::names_a_clock`);
- the writer of a reply walks the id where it is written, since a lent id may be shorter, and its
  refusal is the engine's: a reply the writer cannot write is answered as `unwritable-reply` says,
  so the engine asks nothing of the id ahead of the send.

Bytes of flash over main 36bbdf6af4a, RAM 0 in every image:

| Form | nostd | pdef | api | ship |
|---|---|---|---|---|
| 13ce9663311: one walk out of line for a reply's two askers | +48 | +112 | +288 | +336 |
| c618978f63e: the writer's walk in place, the engine's out of line | +48 | -64 | +48 | +168 |
