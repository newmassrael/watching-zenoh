# The put's transport: one send

The design of step OL-8d1 (`deploy/size-steps/register/OL-8d1.toml`), the first step of OL-8d of
`docs/size/win-design/sessions-one-layer.md` section 4 (PUT to its bound). It replaces the three
layers a network message crosses between the session's send of it and its conduit's send place by
one body, as zenoh-pico's transport sends every network message by one function. Figures marked
[measured] are read from the symbol receipts of the size verdict of tree `2327a25e805d` (the put
lane's tip after its one-body step), images nostd (`pico-client-coop-nostd`), pdef
(`pico-default`) and api (`pico-api-coop-nostd`), and, for zenoh-pico, from the size ledger's
explain reports of main `6a881c21dad1` (cases `pico-api-coop-nostd` and `pico-client-coop-nostd`;
the ledger keeps no explain report of pdef). Figures marked [estimate] are this note's, replaced by
the step's verdict once it is built.

## 1. zenoh-pico, line by line

A put reaches the wire through two functions of the transport, each one body
(`vendor/zenoh-pico/src/transport/common/tx.c` @ `static z_result_t _z_transport_tx_send_n_msg_inner(`):

| function | what each part does | api | client |
|---|---|---:|---:|
| `_z_send_n_msg` | picks the transport by its type (unicast client, unicast peers, multicast, raweth) and calls the transmit of it | 397 | 443 (transmit inlined) |
| `_z_transport_tx_send_n_msg` | takes the transmit mutex as the congestion control says (`_z_transport_tx_mutex_lock(ztc, cong_ctrl == Z_CONGESTION_CONTROL_BLOCK)`), and inline: opens a frame where the batch holds none (`__unsafe_z_prepare_wbuf`, `_z_transport_tx_get_sn`, the frame header), encodes the message, flushes an express one or counts it into the batch (`_z_transport_tx_flush_or_incr_batch`), refits a batch that overflows (`_z_transport_tx_batch_overflow`), lets go of the mutex | 1,328 | (in the above) |
| `_z_transport_tx_send_fragment` | a message past the batch, as fragments | 396 | 396 |
| `__unsafe_z_prepare_wbuf`, `__unsafe_z_finalize_wbuf` | a stream's length prefix | 150 | 150 |
| `_z_transport_message_encode`, `_z_frame_encode` | the frame header | 318 | 294 |
| **the transport's send** | | **2,589** | **1,283** |
| `_z_link_send_wbuf` | the write to the link | 252 | 252 |

There is no value built to carry the message between the two functions: `_z_send_n_msg` hands
the transmit the message, its reliability and its congestion control as arguments, and the
transmit reads nothing of the session.

## 2. wz, by body [measured]

The same work in wz, from `SessionLinkActions::put_by` (which builds the Push's writer) to the
link:

| body | what it does | nostd | pdef | api |
|---|---|---:|---:|---:|
| `SessionLinkActions::dispatch_network_message_in` | unpacks the `OutboundMessage` its sender packed, reads the deferral, the plan, the gate, the stats, the block-first schedule, the control barrier, makes the `DeadlineAsk` and the `ConduitTake`, packs `PushOn` and `FrameEmit`, reads the answer | 648 | 1,044 | 1,044 |
| `TxRoute::push` (inlined into its callers) | takes the conduit's lock as `ConduitTake` says | - | - | - |
| `TxRoute::write` | unpacks `PushOn` and `FrameEmit`, builds `PlaceMessage`, reads the windows, flushes a frame the message does not join, calls the place | 3,372 (the place inlined) | 375 | 375 |
| `TxRoute::send_lent_on` | the same for a lent frame | 695 | 302 | 302 |
| `PlaceState::push_within`, `write_message`, `send_batch`, `batch_from`, `room_behind_held`, `offer_held`, `send_unframed`, `flush`, `release` | the conduit's send place: the frame, the batch, the room | 714 | 3,450 | 3,450 |
| `PlaceState::chain_from`, `IoOf as PushIo` (`admit_chain`, `bytes`, `holds_claim`, `claim`, `release`), `message_digest` | the chain of fragments | 0 | 2,569 | 2,569 |
| `TxRoute::drain_conduits`, `flush_conduit` | the barrier and the window's flush | 80 | 164 | 164 |
| **the transport's send** | | **5,509** | **7,904** | **7,904** |
| `StreamFlow::hand_over` | the write to the link | 586 | 634 | 634 |

The message crosses these layers as `OutboundMessage` (its `Outbound`, its count and its writer),
zenoh-pico's `_z_network_message_t`, and three carriers more, each packed by one body and unpacked
by the next: `DispatchPass` (the stage and whether the send is the caller's own), `PushOn` and
`FrameEmit` (from the dispatch to the route). zenoh-pico has none of the three.

## 3. The structure that replaces them

`OutboundMessage` stays: it is the one message value, the session's form of zenoh-pico's
`_z_network_message_t`, read alike by a link's dispatch and a group's send. What goes is the
packing between the layers that read it.

Two senders end in the transport today: a link's dispatch (`dispatch_network_message_in`) and a
group's send (`GroupTx::send_within`). Each makes the message's deadline, chooses how the
conduit's lock is taken, fences the link for a control message, packs `PushOn` and `FrameEmit` and
calls `TxRoute::push`, which takes the lock and calls `TxRoute::write`, which unpacks them, reads
the windows and calls the conduit's send place; each then drains the conduits behind an express
message. One body of the route, the transport's send, takes the `Outbound` and its writer with
the sender's two facts (whether it holds the room, and how it may wait for the lock), and does all of
that once: the fence, the deadline, the take, the windows, the place, the express drain. The
dispatch keeps what only a session reads (the deferral of a caller's own send, the plan and its
gate, the stats, the block-first schedule, the barrier across conduits) and calls it; the group's
send calls it after its availability gate. No kind of message and no sender keeps the old path.

## 4. What the step deletes

- `TxRoute::write` and `TxRoute::push`, one body after the step;
- the carriers `PushOn`, `FrameEmit` and `DispatchPass` (the stage and whether the send is the
  caller's own, two arguments);
- the dispatch's repacking: its rebuild of `Outbound` to read `droppable`, the deadline and the
  take it makes, and its packing of `PushOn` and `FrameEmit` for the route;
- the group's copy of the same in `GroupTx::send_within`: its fence, deadline, take, packing and
  express drain;
- `TxRoute::send_lent_on`'s own copy of the window read, which reads the same windows;
- the session's express drains, `flush_express` and `flush_if_express` and the eleven sends
  that called them, and the express argument of the session's inner sends.

## 5. Targets

| case | today [measured] | after this step [estimate] | OL-8d's bound (1.13 of zenoh-pico) |
|---|---:|---:|---:|
| nostd | 5,509 | 4,800 to 5,200 | 1,450 |
| pdef | 7,904 | 7,000 to 7,400 | (no explain report: read on api) |
| api | 7,904 | 7,000 to 7,400 | 2,926 |

The step takes the layers between the session and the place; what stays over the bound after it is
the place's own work, which OL-8d's next step (the chain, `chain_from`) and the codec lane's frame
header take.

**Measured.** The three steps together, against their merge base with main (399a0309c7, by
`scripts/size-verdict.sh`): nostd +340 (text +328, rodata +12), pdef -1,440, api -1,576, RAM +0 on
each; the release DLL could not be read (its action failed on the base). On nostd the route's
write (-3,285) left the place's push (+3,066), and the one body adds its own frames: the write
under the conduit's lock (+509), the route's send (+380) and the Push's writer (+381), which the
session's two sends inlined as closures before.

**RAM.** No static or heap byte moves: the carriers are values on the sender's stack, and the one
body holds what they held. The stack bound (`stack_bound_gate.py --contract`) is read again on the
step, as one frame replaces three.

**Performance.** The put's instruction profile names `dispatch_network_message_in` and
`TxRoute::write` among its five heaviest bodies; their self cost is the packing and unpacking this
step deletes.

**Held by.** The transport's tests as they stand (`transport_tx`, `send_place`, the engine's
`tx_expiry`, `congestion`, `short_writes`, `plain_put`), and the group's sends. No behaviour
moves but the relay's drain of step 2 (section 6).

## 6. Steps

1. One body of the route (`TxRoute::send`): the dispatch and the group's send call it, and
   `TxRoute::write`, `TxRoute::push` and the carriers go.
2. The express drain in that body: an express message drains its conduit and the more urgent
   ones once its conduit's lock is let go, read off the message's own QoS
   (`Outbound::express`), as zenoh reads it off the message
   (`io/zenoh-transport/src/common/pipeline.rs` @ `if !self.batching || $msg.is_express()`).
   A frame the drain hands a link that fails it is told with the message (`PushOutcome::Lost`),
   so a sender that answered the loss of its drain still does. The session's drains after each
   send go. One behaviour moves: a router relays a Push with the express bit it received, and
   the relay now drains it as zenoh's does, where the relay's `express` argument, always false,
   drained nothing.
3. The `express` argument of the public sends, which step 2 leaves unread: of
   `send_network_message`, `send_network_message_qos`, `send_network_message_asked`,
   `try_send_network_message_qos`, `try_send_network_message_asked`,
   `try_send_encoded_push_qos`, `send_network_message_relayed`,
   `send_network_message_reserved` and its chain form, `send_promised_message`, the express
   flag of `egress_judged_for_room` and `egress_judged_message`, `SendAs::express` and
   `PlainPutParams::express`, and their forwards in the face, router and runtime crates.
4. The write under the conduit's lock in the one body: `TxRoute::write_under_lock` goes, and the
   lock is taken at one site whether its sender waits for it or not (`TxConduits::take_conduit`,
   over the runtime's `take_own_lock`), so the write is compiled once in the send; the drain of
   the conduits takes alike. Where one place compiles it and no lean message pushes, the place's
   push is inline in the send.

## 7. Proof of completion

What the finished replacement deletes, in bytes linked now (symbol receipts of the size verdict of
`c03b1ae200`, the tip after step 3), and the one body that replaces them, measured on the step
that builds it (`c7df67235b`, step 4):

| body | nostd | pdef | api | ship |
|---|---:|---:|---:|---:|
| `TxRoute::write_under_lock` | 509 | 441 | 441 | not read |
| `TxRoute::send`, its own frame before step 4 | 380 | 627 | 627 | not read |
| `PlaceState::push_within`, its own frame where one place compiles it | 3,066 | stays | stays | not read |
| **(a) deleted** | **3,955** | **1,068** | **1,068** | not read |
| **(b) `TxRoute::send`, one body** | **3,440** | **835** | **835** | not read |
| **(b) - (a)** | **-515** | **-233** | **-233** | not read |

pdef and api compile two places (a group's and a link's) over one body of the place, whose push
stays out of line there. The release DLL is not read: its action fails on the base, where
`size_image.py` cannot import `pinned_cc`.

So far, the four steps against their merge base with main (`3f61d71de9`, by
`scripts/size-verdict.sh` on `c7df67235b`): nostd -236 (text -248, rodata +12), pdef -2,080,
api -1,776, RAM +0 on each; ship not read. Steps 1 to 3 alone read nostd +340, pdef -1,440 and
api -1,576 against `399a0309c7`.

The Push's writer stays one call through `&dyn WireWrite`: the place's push writes every message
through it, and nostd links three writers that reach it (the Push's, a declaration's, an
interest's), pdef and api more. A push monomorphic in its writer would be one copy of the place's
push (2,385 to 3,066 bytes) per writer, against one indirect call per message.
