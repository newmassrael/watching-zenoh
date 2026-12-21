# The zenoh-c family's receive against zenoh-c and zenoh-pico

Status: reference, 2026-11-29.

The zenoh-c ABI (`wz-capi-c`) received on the AP engine (a tokio runtime per session and per face,
a `TokioSession` per face behind `SharedSession`, a staged delivery); its steps E1 to E7 cut that
engine's per-message work, and the ABI now runs on the cooperative engine
(`docs/design/tokio-engine-exit.md`, T3). What stays here is the gap reading the lanes were
priced from (section 1) and the line reading of zenoh-pico's receive with the one walk's targets
(section 4.5), which `one-receive-walk.md` carries on.

## 1. The gap

Ir per received message, 8-byte payloads over TCP, the subscriber listening, read by
`scripts/pico-compare.sh subprofile-c` at `cd4e64b41a` (2026-11-28); the stage figures are the
per-function reading of tree `4738110d4b`.

| arm | Ir per message |
|---|---:|
| P, zenoh-c 1.10.2 | 7,615 |
| W, `wz-capi-c` (`wz-zenoh-c_defconfig`) | 11,020 |
| W/P | **1.45** |

What the AP engine paid beyond the read and the decode, by stage:

| what | where | Ir |
|---|---|---:|
| the housekeeping `SharedSession::dispatch` runs after every event | `wz-capi-core/src/faces.rs` | 895 |
| six readings of the clock a message | `drive_core` x3, the get sweep, `stamp_rx_activity`, the liveliness-get sweep | about 600 |
| the frame's storage, an `Arc<dyn RxStorage>` made and freed per frame | `poll_framed`, `drop_glue<DriverLoopOutcome>` | 367 + 221 |
| the per-face observer's lock and the staged delivery | `SlotObserverOf`, `DeferredSampleSink`, `DeferredFireQueue` | about 2,500 |

## 4. Steps

E1 to E7 (the sweeps at the deadline wake, one clock reading a turn, the frame lent where it lies,
the faces sharing one table set, each face pumped over the session's unicast transport) were
steps on the AP engine; git history and the ledger keep them, and that engine no longer carries
the ABI.

### 4.5 The one receive walk: zenoh-pico's receive read by line, and the targets

The replacement this lane carries to its end (main's scope of 2026-11-29): the copying receive (`UnicastRx::dispatch_frame`, `drive::parse_frame_payload_out_of_line`, `dispatch_link_event_in`'s decode into a `FramePayload`) deleted from every caller, the C engine's and the tokio runtime's; the about nineteen `owned_records` sites (`wz-session-core/src/driver_loop.rs` @ `pub fn owned_records(`) reading the one record view; both size cases smaller and the receive Ir not higher. Intermediate commits may grow; the judgement is at the finished replacement.

**zenoh-pico's receive, read by line.** zenoh-pico 1.10.2 (`vendor/zenoh-pico`), the unicast client's path from the read task to the subscriber's callback. Bytes are each function's bytes summed over the areas of the size ledger's explain documents of 2026-11-29 (`explain-pico-client-coop-nostd.json`, `explain-pico-api-coop-nostd.json`, schema 6, pin `6a881c21dad1`); a function the compiler inlined into its caller has no row of its own and is counted in the caller.

| stage | line (rooted path @ needle) | what it does | client B | API twin B |
|---|---|---|---:|---:|
| the read task | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `_z_fut_fn_result_t _zp_unicast_read_task_fn(` | the executor's task: one read, then a wake time | 254 | 409 |
| the read | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `z_result_t _zp_unicast_read(_z_transport_unicast_t *ztu, bool single_read) {` | resets the one rx `zbuf`, reads into it, hands the bytes to the walk; `_z_unicast_client_read` (`@ static bool _z_unicast_client_read(`) is inlined: a stream's two-byte length (`_z_read_stream_size`, `vendor/zenoh-pico/src/transport/common/rx.c` @ `size_t _z_read_stream_size(_z_zbuf_t *zbuf) {`) then the batch, or one datagram | 265 + 33 | 265 + 33 |
| the socket read | `_z_link_socket_recv_zbuf` | the link's read into the `zbuf`'s free tail | 31 | 31 |
| the walk of a batch | `vendor/zenoh-pico/src/transport/unicast/read.c` @ `static z_result_t _z_unicast_process_messages(` | a view of `to_read` bytes (`_z_zbuf_view`, 113), then `while (_z_zbuf_len(&zbuf) > 0)`: `_z_transport_message_decode` one transport message, `_z_unicast_handle_transport_message` it; the read position moved once | 332 + 113 | 332 + 113 |
| the buffer kept or replaced | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `z_result_t _z_unicast_update_rx_buffer(` | a new `zbuf` when a sample kept a reference to this one (the heap wz does not take) | 168 | 168 |
| the transport message | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `z_result_t _z_unicast_handle_transport_message(` | a switch on the MID: Frame, Fragment, KeepAlive, Close | 191 | 191 |
| the frame | `vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_frame(` | the SN check per reliability, then `while (_z_zbuf_len(msg->_payload) > 0)`: `_z_network_message_decode` one record, its reliability set, `_z_handle_network_message` it: ONE walk over the frame, each record decoded and dispatched before the next is read | 358 | 358 |
| the decode | `_z_transport_message_decode` 241, `_z_frame_decode` 93, `_z_network_message_decode` 373, `_z_push_decode` 203, `_z_push_body_decode` 284, `_z_put_decode` 304, `_z_msg_ext_decode_iter` 165, `_z_msg_ext_decode` 76, `_z_declare_decode` 139, `_z_declaration_decode` 399, the clears `_z_t_msg_clear` 102 and `_z_n_msg_clear` 70 | the codec's reads, one struct per message filled where the bytes lie (slices alias the `zbuf`) | 2,449 | 2,449 |
| the dispatch | `vendor/zenoh-pico/src/session/rx.c` @ `z_result_t _z_handle_network_message(` | a switch on the record's tag: Declare, Push, Request, Response, ResponseFinal, Interest, OAM | 659 | 773 |
| the request | `vendor/zenoh-pico/src/session/rx.c` @ `static z_result_t _z_handle_request(` | a query to the queryables, or a put or delete carried in a request | 408 | 471 |
| the push | `_z_trigger_push` 55, `_z_get_keyexpr_from_wireexpr` 261 (twin 309), `_z_trigger_subscriptions_impl` 362 (`vendor/zenoh-pico/src/session/subscription.c` @ `z_result_t _z_trigger_subscriptions_impl(`; twin 374) | the key resolved, the matching subscriptions taken, the callbacks called | 678 | 738 |
| the twin's queries | `_z_trigger_queryables` 516, `_z_trigger_reply_partial` 38 (client 7) | a request to the queryables, a reply to its get | 7 | 554 |
| the twin's group | `vendor/zenoh-pico/src/transport/multicast/read.c` @ `static z_result_t _zp_multicast_process_messages(` 280, `_zp_multicast_read` 207, its task 197, `_z_multicast_recv_zbuf` 263, `_z_multicast_update_rx_buffer` 177, `_z_multicast_recv_t_msg` 154, `vendor/zenoh-pico/src/transport/multicast/rx.c` @ `z_result_t _z_multicast_handle_transport_message(` 2,708 (its frame, fragment and join inlined) | the same walk over a member's datagram, the member found by its address | 20 | 3,986 |
| **the receive** | | | **5,966** | **10,871** |

What the read shows: zenoh-pico has ONE walk (`_z_unicast_process_messages` over transport messages, `_z_unicast_handle_frame` over records) and ONE record type (`_z_network_message_t`) that every receiver reads; a record is decoded where it lies and dispatched before the next is read; there is no second, copying decode of a frame and no second record type. Its policy work is none (zenoh-pico has no ingress interceptor on a client), so wz's admit (ingress (1) to (3) below) is work beyond the preset and must cost nothing where no policy is stated (the whole/refused fast path).

**wz's receive in the same cases, read off the same documents** (the cooperative engine; the C engine's tokio receive is not in these images):

| stage | wz bodies (bytes over every area) | client B | API twin B |
|---|---|---:|---:|
| the read and the walk | `UnicastRx::dispatch_datagram` (2,051; twin 2,225), `drive::dispatch_copied` (the in-place control read's entry: 681; twin 675), `drive::walk_records_in_place` and its record closure (499; in the twin `walk_lent_payload` 5,215, the group's walk, `group-as-face.md` 6.6), `CoopEngine::drive_link` (1,268; twin 7,737), `read_direct` (591) | 5,090 | 15,852 |
| the decode | `network_message::read_push` (2,905; twin 3,008), `read_declare` (3,011), `sce_forge_runtime::chain::read_chain_into` (287; twin 265), `ExtEntryIn<Lent>::read_into` (180; twin 129) | 6,383 | 6,413 |
| the delivery | `DirectSink::event` (2,299; twin 7,569), `CoopEngine::deliver`'s closure (752; twin 8,110), `hand_row_by_row`'s closure (750; twin 535) | 3,801 | 16,214 |
| **the receive** | | **15,274** | **38,479** |

(The control read `read_control_in_place`, 5,083 and 2,508, and the fragment read `fragment_in_place`, 3,137 and 3,049, are `base-transport.md` T3 and T4 and are not counted here. A body inlined across stages is counted once, in the stage of its symbol.)

**What the replacement removes from these images, and the targets.** The two cases build the in-place receive alone: no `dispatch_frame`, no `parse_frame_payload_out_of_line` and no `owned_records` site is linked in either, so deleting the copying receive moves them 0 by itself. What does move them:

| part | client | API twin | receive Ir (client, a Push) |
|---|---:|---:|---:|
| the one record view: `InPlaceRecord`'s private `LentRecord` (`driver_loop.rs` @ `enum LentRecord<'a, 'f> {`) and the walk's `WalkedRecord` (`network_message.rs` @ `pub(crate) enum WalkedRecord<'r, 'f> {`) one public type; the match that turns one into the other (`driver_loop.rs` @ `one: crate::network_message::WalkedRecord<'r, 'f>,`) gone | -150 to -300 | -200 to -400 (the group's `scope_lent_record` stays B2's) | -5 to -15 (one match a record less) |
| Declare read as its view (`DeclareView`, the codec lane's RD3, below): `read_chain_into` and `ExtEntryIn<Lent>::read_into` deleted with the lent Declare's wire-expression read | -300 to -450 | -250 to -400 | 0 on a Push |
| `effective_qos` a field of the view, the admit question on `EventSink` with a default that the walk folds where no policy is stated | 0 to +40 | 0 to +40 | 0 (the default answer is a constant the walk folds) |
| **the replacement** | **-410 to -710** | **-410 to -760** | **not up; -5 to -15** |

The stage targets beyond this lane (each stage at or under zenoh-pico's: read and walk 1,745, decode 2,449, dispatch and delivery 1,752 in the client) are `base-transport.md` B-steps and `api-twin-budget.md` section 3.2's one sink; this lane's part of them is that one walk and one record view are what those steps then cut.

**Declare as its view (scope added 2026-11-29).** The codec lane (codec-forge) stopped at its step RD3: its RD2 put the Interest on the one `ChainAdmission` hook as `InterestView`. Because the record view is this lane's, the Declare's conversion is this lane's too: when the walk's record view is defined, Declare enters it as `DeclareView`. The hook carries the chain's position (`ChainAdmission::declare(envelope)`: entries judged against `Network(Declare)` while the envelope is open, the first entry with its Z bit clear closing it; entries after it only flag what the screen cannot pass), the kind comes from `DeclareViewVariant` (its default arm read as Final) and `judge_entries(Declaration(kind), ...)` runs after the read, only when the flag is set. `read_chain_into` and `ExtEntryIn<Lent>::read_into` are deleted with the copying receive. The receivers moved to the view are those the codec lane listed for RD3 (`pubsub`, `declaration_sync`, `declare::liveliness_get`, `liveliness_subscriber`, `liveliness`, `remote`, `observer`, `wz-capi-coop`'s registry).

**The seam left to the group-as-face-rows lane.** `multicast_member_scope::scope_lent` and `Retraction::lent` make a lent Declare that `driver_loop::scope_lent_record` lends as a member's record. They are the group's (`group-as-face.md`, B2) and stay as they are here: with the record a view they must make a `DeclareView` (`Retraction::lent` an `UndeclXView` with no extensions), which that lane does where it folds the group's walk into the links'. Until it lands, the Declare's view conversion keeps a bridge from the lent Declare those two make to the view, compiled only where a group lends its records (the gate of `InPlaceRecord::sender`), and the bridge goes with B2.

**Why the tokio runtime still decodes a copy today, and what ends it.** `drive_core` (`wz-runtime-tokio/src/session_glue.rs` @ `async fn drive_core<D, T, K>(`) takes an OWNED `DriverLoopOutcome` from `poll_and_dispatch_timed` (`dispatch_link_event_at`, the copying receive) because `SessionDrive::take` runs the ingress stage between the decode and the dispatch: the namespace strip and the host's decorator (`SharedSession::ingress`, `Session::apply_acl_ingress`) drop messages of the batch and rewrite a kept one's QoS, which they can do only to an outcome they own. Nothing else in the loop needs the copy: `on_event` is synchronous and runs inside the turn, so the datagram can be lent to it for the walk, and the after-dispatch drain is awaited after the walk ends. So the copy is needed exactly until ingress (2) and (3) make the policy the per-record admit answer; after (3) `drive_core` reads in place through the same walk, and the copying chain (`dispatch_link_event_in`, `dispatch_unit`, `dispatch_unit_in`, `read_unit_in`, `decode_unit_in`, `UnicastRx::dispatch_frame`, `parse_frame_payload_out_of_line`) and every `owned_records` site are deleted in the commit after it. That is the next item after ingress (3), in this lane.
