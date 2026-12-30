# A face's fragments rejoined in zenoh-pico's shape, and the receive layers they leave

Status: in progress, 2026-12-14.

Step D1.10, fixed 2026-12-04 before any code of the step (coordinator, the same day), on `f3c2fab616`. It
replaces the D1.10 row of `receive-one-reader.md` section 8, whose named deletes were gone
before the step began: `431653cc63` deleted `dispatch_copied` and made the unit's one dispatch
(`drive::read_unit`, `dispatch_unit`), a control message is an arm of it, and a rejoined
message is walked by the session sink's one walk (`EventSink::walk_lent`), as a `Frame`'s is.
What is left of the transport's receive is the reassembly Router and the layers it brings into the
face's batch loop, and this note is that step.

## 1. The ruling it follows

The preset contract (owner, 2026-12-02): a preset's contract is exactly the contract of what it
stands for, and a guarantee stronger than that is a switch, off in the preset. zenoh-pico rejoins a
fragmented message in one buffer for each peer and each reliability. The reassembly Router (a
pool of chains shared by the session's faces, a quota of chains a face, a deadline a chain, a
reliable first fragment left unread until a buffer is free, a chain displaced by another) is
stronger than that, so it goes behind a switch, off in the zenoh-pico preset. Where the switch is
on, the Router stays as it is, its slots the SCE reassembly machine (the logic-to-SCE track's); the
form without it is a straight buffer that needs no machine.

Not taken: one hold of the session's facts for the control arm's judgement. The judgement takes the
facts' lock three or four times a message and about 300 B of the image in all, and between its
holds it calls what must run outside that lock (the auth and multilink dispatch, the link's
admission); one hold would reorder its checks, and with them which refusal a message that fails two
of them gets. The handshake's bodies move with D1.7.

## 2. zenoh-pico's receive of a fragment, by line

`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `static z_result_t _z_unicast_handle_fragment_inner(`,
and the same body for a group's member in `src/transport/multicast/rx.c` @
`static z_result_t _z_multicast_handle_fragment_inner(`:

- the buffer is the peer's for the fragment's reliability (`_dbuf_reliable`, `_dbuf_best_effort`),
  with a state of three values (`_Z_DBUF_STATE_NULL`, `INIT`, `OVERFLOW`);
- the SN gate first: a fragment whose SN does not follow the channel's clears that buffer and is
  dropped; a `Frame` the gate drops clears it too (`_z_unicast_handle_frame`);
- a fragment whose SN is not the next one after the channel's last clears a buffer that holds
  bytes, and is dropped (`// Check consecutive SN`); the channel's last is the last `Frame` or
  `Fragment` its gate admitted (`_sn_rx_reliable`, which `_z_unicast_handle_frame` stores too), so
  a message cut short is ended by the next message's first fragment whatever frames came between;
- with the fragment markers negotiated, the start marker resets the buffer, a fragment with no
  start on an empty buffer is dropped, and the drop marker resets it;
- the buffer is allocated at the first fragment, `Z_FRAG_MAX_SIZE` long; an allocation that fails
  returns `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, and the read drops the peer
  (`src/transport/unicast/read.c` @ `_Z_ERROR("Dropping peer due to processing error");`);
- a fragment that would pass the bound turns the state to `OVERFLOW`, and the last fragment of an
  overflowed message drops it, the link kept;
- the last fragment (`M` clear) decodes the buffer's messages and hands each on, then frees it;
- no deadline: a partial message waits for its next fragment, or for the gate or the consecutive
  check to clear it.

## 3. wz today, and its bytes

Read with `nm -S` from the builds of `size-main-1202` (12-04 03:54, the tree just before
`431653cc63`), `pico-api-coop-nostd` (api) and `pico-client-coop-nostd` (client):

| body | api | client |
|---|---:|---|
| `driver_loop::rejoin_fragment` (the Router's ingest inlined) | 2,774 | inlined in `fragment_in_place` |
| `drive::fragment_in_place` | 681 | 2,509 |
| `ReassemblyDispatcher::census`, `::stage`, `::init_in` | 801 | 534 |
| `Slot::end`, the SCE slot machine (`process_event`, `start_slot_engine`, `turn_slot_engine`) | 464 | 464 |
| `LentStaging::has_room`, `IngestPlan`, `abort_rejected_channel`, `abort_peer_chains` | 390 | 172 |
| `place_session_with_router` | 101 | 101 |
| the Router's | 5,211 | 3,780 |

Beside these, inlined where they are read: the lend of the Router to the face's receive
(`LinkRx::lent`, `RouterLend::lend_alone_for`, `with`, `ready`, `DatagramPath::RouterHeld`), the
chain buffer a reliable fragment waits for (`DatagramPath::FragmentHeld`, `DatagramResume::for_buffer`,
`waits_for_chain_buffer` asked three times a pass in `pump_turn` and `holds_input`), the chains'
deadline in the pump's due (`walk_pump`'s sweep and `router.due_ms()`), and the member chains of
a group's read (`GroupStep::read_one`). zenoh-pico's two fragment bodies and its transport
message's are about 2,300 B together (`receive-one-reader.md` 8.3, G6).

## 4. The structure

**The switch.** Capability `reassembly-router` (`WZ_CAP_REASSEMBLY_ROUTER`) in
`deploy/wz-config.toml`: on in a build that names nothing, off in the zenoh-pico preset
(`upstream_off = ["zenoh-pico"]`), `abis = ["core", "pico"]`; a cargo feature of the same name
on `wz-capi-coop`, as `concurrent-reads` is. The tokio engine's runtime keeps its Router whatever
is named.

**Off: one buffer a peer and a reliability** (`wz-session-core`, a new `face_rejoin` module):

- `FaceRejoin`: two `RejoinBuf`, reliable and best-effort, each pico's three states, the bytes
  written so far and the chain buffer it holds while a message is being rejoined. It is the face's
  own: a column of the face's receive (`UnicastTransport`'s stage), so nothing is lent to the
  receive and nothing is asked whether it is lent.
- It is the `RxReassembly` of the unit's one dispatch (`drive.rs`), as the Router is. A `Frame` or a
  `Fragment` the gate drops touches no buffer, zenoh's rule: zenoh-pico's clear there is judged a
  defect (`z_declare_subscriber 0 scene-stale-head-amid-fragments` in
  `deploy/capi-pico-differential/cells.toml`). For a fragment, whether its SN is the next one is the verdict of the head's gates (`admit_head_in_place`), judged against
  the channel's baseline before they move it (`FaceFragment::follows`), and whether it is the next of
  its message is asked of the last fragment the buffer read: a `Frame` between the two ends the
  message, as zenoh's defragmentation ends it, where zenoh-pico joins them, a defect
  (`z_declare_subscriber 0 scene-fragment-across-a-frame` in the same file); then pico's checks in
  pico's order (consecutive, markers, the first fragment's buffer, overflow,
  the last fragment); the last fragment's message walked by the session sink's one walk where the
  buffer holds it, then the buffer given back.
- The buffer comes from the session's pool of chain buffers (`REASSEMBLY_CHAINS`, each
  `PICO_FRAG_MAX_BYTES`, lent by the arena as today), claimed at the first fragment as zenoh-pico
  allocates it there. A first fragment that finds none free ends the link, of either reliability,
  as zenoh-pico drops a peer whose buffer it cannot allocate. The memory the arena reserves does not
  change; the per-face quota of chains goes, a peer holding two at most by the shape. (Superseded
  2026-12-22 by `reassembly-pool.md` section 8: the table holds every link's pair, so a first
  fragment never finds none free for want of a shared buffer.)
- A group's member row holds its own `FaceRejoin`, as zenoh-pico's member entry holds its two
  buffers; the member's read stages through it.
- No deadline: the pump's due names no chain, and nothing sweeps.
- The MCU's session of one link (`run_session`, `session_drive::DefaultStage`) stages through it
  too, over the heap or over the slots of its `reassembly_pool_mcu` table (`ReassemblyArena`). It
  kept a Router of its own until 2026-12-31, which timed a reliable chain out after 500 ms with
  nobody told.

**What leaves the off form.** The Router and its lend (`LinkRx`'s `router`, `lend`, `place`;
`RouterLend`; `DatagramPath::RouterHeld`), the wait for a chain buffer (`FragmentHeld`,
`DatagramResume::for_buffer`, `waits_for_chain_buffer`), the chains' sweep and due in
`walk_pump`, `face_routers`' per-face quota and the group's member chains in the Router. A kept
datagram's resume for a host with no room (`DatagramResume::at`) stays: it is not the Router's.

**On.** Every body of section 3 as it is, and the layers above.

## 5. Acceptance, fixed before code

- **Bytes** (`nm -S` t/T sum, the size lane's, after landing): with the switch off, the api image
  at least 3,500 B under its reading before the step and the client at least 2,500 B; the
  fragment arm of each, link and member together, at most 1,100 B.
- **The Router is out of the off form**: `nm` of the api and the client images built with the
  switch off names no symbol of `reassembly_dispatch`, `ReassemblyDispatcher`, `reassembly_slot`
  (the SCE machine), `RouterLend` or `rejoin_fragment`: 0.
- **Fragment Ir** (section 8.1's row): at or under zenoh-pico's in the same run (M0 1.06).
- **The on form unchanged**: every test below that names the Router passes as it is, in a build
  with the switch on.
- **Every axis of section 7** at or under its reading before the step, in both forms.

Tests that must pass unchanged with the switch on: `face_routers.rs` (all), `listen_host.rs`
`a_chain_staged_in_a_quiet_faces_router_costs_the_face_no_look_a_batch` and
`a_chain_staged_in_a_quiet_faces_router_ends_at_its_deadline`, `arena.rs`
`a_reports_pool_of_chains_is_the_sessions_whatever_its_links`,
`a_session_rejoins_as_many_chains_at_once_as_its_config_states` and
`each_face_read_where_it_lies_claims_its_chains_from_the_sessions_one_pool`, `on_use.rs`
`an_on_use_sessions_chains_are_sized_by_the_plan_and_lent_no_table`, `direct_receive.rs`
`a_stream_of_fragmented_messages_runs_no_bookkeeping`, session-core's reassembly and drive tests.

Tests that must pass in both forms: `wz-capi-pico`'s `fragmentation_roundtrip`
(`a_fragmented_put_is_rejoined_up_to_the_ceiling_and_dropped_past_it`,
`a_put_past_every_ceiling_is_sent_as_pico_sends_it_and_dropped_by_the_receiver`) and
`direct_receive.rs`' fragment walk.

New tests of the off form, each red on the line named:

| test | red when |
|---|---|
| `a_message_in_fragments_is_rejoined_in_its_faces_buffer_and_walked_once` | the last fragment's records are walked twice, or not where the buffer holds them |
| `a_fragment_that_is_not_the_next_drops_the_partial_message` | the gate's verdict is not read |
| `a_cut_chain_leaves_its_peer_the_next_chain_whole` (session-core's bundle tests) | the first fragment behind the frame that ended the message under way is dropped with it |
| `a_frame_between_two_fragments_ends_a_links_message` (session-core's bundle tests) | a fragment is judged against the channel's last `Frame` or `Fragment` alone |
| `a_message_past_the_bound_is_dropped_at_its_last_fragment_and_the_link_stays` | an overflow ends the link, or the message is handed |
| `the_start_marker_resets_the_buffer_and_the_drop_marker_drops_it` | the markers are read with none negotiated, or not read with them |
| `a_stale_head_leaves_the_message_under_way_on_its_channel` (session-core's bundle tests) | the gate's drop gives the channel's buffer back |
| `a_first_fragment_that_finds_no_buffer_ends_the_link` (both reliabilities) | the fragment is held unread, or dropped with the link kept |
| `a_partial_message_waits_for_its_next_fragment_with_no_deadline` | the pump's due names the chain |
| `a_group_members_fragments_rejoin_in_the_members_own_buffers` | a member's chain lands in another member's buffer |
| `a_lost_link_gives_its_buffers_back` | a redial finds the pool short |

The limit's help (`REASSEMBLY_CHAINS`) says what each form does when no buffer is free.

## 6. Steps

1. The switch, its capability row and the cfg seams; `FaceRejoin` and its unit tests; the unicast
   link staged through it in the off form.
2. A group's member through it.
3. The off form's layers removed (section 4), and the D1.10 row of `receive-one-reader.md` read
   against section 5.
