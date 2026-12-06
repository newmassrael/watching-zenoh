# D4a: one send place for every transport

Status: design and record, 2026-12-06. Owner: the D4 lane (branch `d4-1206`). The steps below
were agreed with the coordinator by message and were not written down anywhere else. They were lost
twice, so this file now holds them: which steps landed, which wait on the branch, and what is out
of scope and why.

## 1. D4 and where D4a sits

D4 gives a unicast link and a multicast group one transmit structure. zenoh-pico has one:
`_z_transport_common_t` (`include/zenoh-pico/transport/transport.h`), holding `_wbuf`, `_sn_tx_*`,
`_mutex_tx` and `_transmitted`, which both its unicast and its multicast transports embed.

| step | what | state |
|---|---|---|
| D4a | one send place (`send_place::SendPlace`): batch bytes, conduit and channel numbers, a held datagram, written by links and groups alike; the driver seam is `offer` / `wait_room` | this file |
| D4b | one sequence-number holder for links and groups | pulled into D4a as step 2c |
| D4c | one spoke/heard column: the link's `spoke` and the group's beacon due by one `_transmitted` rule, in the due-column form of `c-abi-migration/transport-l2.md` 6.4 | after D4a |
| D4d | what is left of `Core::join_group` once D2-2b is subtracted | after D4c |

Rulings that bind every step:

- Each commit keeps the API image (`pico-api-coop-nostd`) at or below its merge base. The
  coordinator measures size and transmit Ir (cooperative and tokio).
- D4 does not wait on TR6. Charts come after D5 (U5-7 is TR6).
- `transport_tx::GroupTx` is deleted by T9 (`tokio-engine-exit.md`), not here. D4a only stops the
  cooperative engine and the MCU paths from using it.
- In lend-only and heap builds alike the cooperative engine has one body (`SendPlace`). The tokio
  slot path stays until T9.
- One send place is the pico contract. A `transport-qos` build holds one per conduit, as an array
  with the same body.

## 2. D4a's steps

| step | commit | subject | on main |
|---|---|---|---|
| D4a-1 | `92800158b6` | Name the group's send place a transport's (`group_send.rs` becomes `send_place.rs`) | yes |
| 2a | `0b882e39fa` | Write a send place's batch where it is lent (`BatchLend`; the group keeps `OwnBatch`) | yes |
| 2b | `576992da5c` | Let a send place's sender decide how a message rides (`push_riding`, `PlaceWire::frame_room`) | yes |
| 2c | `153d8c8de6` | Number a send place's frames from one SN holder (`TxNumbers`, D4b) | yes |
| 2d-1 | `87e28018e9`, `b9380cc8c4` | Lend a send place's batch through its wire; tell the lender what each batch opens (`BatchFor`) | yes |
| 2d-2 | `c4425cc42d` | Give a link's conduit a send place's wire and bytes (`LinkWire`, `LinkLend`) | yes |
| 2e-1 | `6aedd3581b` | Hold each conduit's frame numbers under its lock (`ConduitTxSn`) | yes |
| 2e-2 | `3895eaf12e`, `882f16d4d1`, `598b565855`, `7d7ad412ec` | Write a link's conduits through send places; the lend-only slot; no frame past the batch | no |
| 2e-3 | `fe45512ad6` | Answer a conduit's push as its send place did (no outcome round trip for a group) | no |
| fix | `3c241ce771` | Sum no lent frame in a build that sends no data | no |
| 2f | (this file first) | the unframed transport messages, section 4 | no |
| D4a-3 | | a stream link's held batch, the remaining drivers, `tx_slot_*` deleted on the cooperative path (section 5) | next, after 2f lands |

What 2e-2 settled, approved by the coordinator:

- A message past the negotiated batch, in a build that cuts no chain, is refused. A heap build
  answers `Codec(BufferOverflow)`. A lend-only build answers `LinkRefused(Oversize)` and counts it.
  The peer reads each frame into a buffer of the batch size the two ends settled on, so a larger
  frame is a wire it cannot take. zenoh-pico sends nothing of such a message. The citations sit on
  `PlaceWire::past_batch`.
- A chain's first fragment is written in the frame's slot.
- A lend-only frame meeting a slot shorter than it is refused `NoTxSlot`, not cut into a chain.
- A build with the heap but without `transport-tx-lend` copies each frame once more, into the
  place's own buffer. No shipped image is that build (the tokio, cooperative and no-heap images all
  lend), so the copy is accepted. The note is in the module doc of `transport_tx/link_place.rs`.
- 2e-2 also tests the multilink conduit move against upstream zenoh's multilink: a transport's
  links share its priority queues.

## 3. The send paths and the send place

Production paths only; tests are left out. Line numbers are left out because they move.

| path | through a send place | where |
|---|---|---|
| unicast network messages (push, request, response, declarations, interest) | yes, the conduit's `SendPlace<LinkLend, ConduitTxSn>` | `TxRoute::push` / `TxRoute::write` |
| tokio group network messages | yes, the same `TxRoute` over the group's link | `transport_tx::GroupTx::send_within` |
| MCU and cooperative group network messages | yes, `SendPlace<OwnBatch<GroupBatch>>` | `group_drive::stage::push_encoded` |
| MCU and cooperative group JOIN and Close | yes, `SendPlace::send_unframed` | `group_drive::tx_state` |
| 1. lowlatency network messages | no | `dispatch_network_message_in`, `transport-lowlatency` branch |
| 2. handshake: InitSyn, InitAck, OpenSyn, OpenAck | no | `send_init_syn`, `send_init_ack_with_cookie`, `send_open_syn`, `send_open_ack`; lend-only `send_init_lent`, `send_open_lent` |
| 3. replay of a held establishment answer | no | `resend_held_answer` |
| 4. Close | no | `write_close_on_this_link`, `send_link_close`, `close_and_take_down`; lend-only `send_close_lent` |
| 5. KeepAlive | no | `send_keep_alive_apart` |
| 6. tokio group JOIN and Close | no | `multicast_pipeline::Link::enqueue_control` |

Rows 1 to 5 leave by `TxRoute::send_wire`, `send_wire_this_link`, `send_wire_urgent_this_link`
or `send_lent_on`, and from there by `TransportTx::emit_on_link`. Below that sit the link drivers
(`send_prioritized`, `send_framed`, `send_urgent`), which a send place writes through too.
Scouting is not a transport's send and is not in the table.

## 4. 2f

In scope (coordinator, 2026-12-06): rows 4, 5 and 6. A KeepAlive, the Closes and the tokio group's
JOIN and Close leave through one door. `send_wire_this_link` and `send_wire_urgent_this_link` are
deleted once nothing uses them.

The rule (coordinator, 2026-12-06): a link's message goes through the link's door, data goes
through the place. `SendPlace::send_unframed` flushes one conduit's place and offers on the
control conduit's reliable channel through that place's wire, which on a link routes by the
conduit (`select_link`). A link's transport messages take their own link instead. A KeepAlive is
urgent: it overtakes what the link holds, and it takes no conduit lock, so it never waits behind a
sender that holds its conduit while it waits for room. The peer's lease judges it. A Close queues
at Background. Only `send_keep_alive` and `close_and_take_down` drain the open batches first.

So the door is `TxRoute::send_unframed(datagram, Unframed)`. It always takes its own link. It
drains the conduits through their places' `flush` only when asked, and takes a conduit lock only
to drain. The tokio group's JOIN and Close use it through `GroupTx`, after the advertise that
reads the numbers. Behaviour stays the same. If the counts or the compression of
`emit_on_link` differ from `Link::enqueue_control`'s `count_control`, the difference is
reported, because it may be a defect, and is not hidden behind a field of `Unframed`.
`SendPlace::send_unframed` stays the MCU and cooperative group's door, where the socket is the
group's one link.

Out of scope:

- Row 1. A lowlatency link frames nothing and numbers nothing, so it has no batch for a place to
  hold. It is another wire, not a send place's job.
- Rows 2 and 3. A lend-only build already writes each in one lent slot, and a heap build in one
  vector, so a move gains little.
## 5. D4a-3 and what lies outside D4a

- D4a-3, the next step after 2f lands, is what the 2b to 2f plan first called 2f: a stream link's
  held batch (`owes_held`), the remaining drivers (lwIP, Zephyr, serial), and deleting
  `tx_slot_*` on the cooperative path.
- `transport_tx::GroupTx` is deleted by T9.
- `wz-session-core --no-default-features --features storage-profile,session-unicast,codec-response-final`
  does not compile. No lane selects that form (every no-heap unicast lane form adds
  `session-slot`), so it is a dead form, recorded as a debt and not as a red of this lane.
