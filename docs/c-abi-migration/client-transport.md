# Migration lane client-transport: the client case's transport area back under its ratchet

Status: the reading and four steps built (CT1 to CT4); B3c declined and B3d built (section 6); the
request to the SCE session written (section 7); R-1, the write buffer's split by owner, built
(section 8); the sessions bodies the main session assigned read, S1 built and the rest declined on
their premises (section 9). Nothing here was built, run or measured by this lane: every byte figure
of a step is an **estimate** read off the case's own inline frames (section 2), to be read on the
size ledger's explain document of the case after the steps land.

The case is `pico-client-coop-nostd` at int-1128m `cd4e64b41a` (explain document of 2026-11-28,
pin `6a881c21dad1`): total 182,670 against zenoh-pico's 170,500 (1.071). Its transport area is
27,063 bytes in 155 bodies against 13,951 in 100 (1.940), over its ratchet of 1.7993 (25,102) by
1,961; sessions are 49,263 against 27,508 (1.791).

## 1. Why the row moved over its ratchet

The area grew by 4,446 from the reading before it (22,617) while sessions fell by 11,339: the D9
ruling (`docs/size/steps/size-steps.md` 8, item 6) placed seven session-core modules in the transport area as
zenoh-pico places the same work, and the row's ratchet was read before them. By file:

| file | bytes now | before the ruling |
|------|----------:|------------------:|
| `link_life.rs` (a face's link life, `UnicastLink`) | 2,133 | 0 |
| `chain_staging.rs` | 876 | 0 |
| `session_init_params.rs` | 287 | 0 |
| `unicast_transport.rs` | 276 | 0 |
| `datagram_peer.rs` | 268 | 0 |
| `peer_init_caps.rs` | 220 | 0 |
| `session_timeouts.rs` | 197 | 0 |
| the rest of the area | 22,806 | 22,617 |

So the row is over by attribution, and what brings it back is form cut in the area as it now
stands. The rest of this lane reads the area's largest bodies line by line for that form.

## 2. The reading: the case's own inline frames

`base-transport.md` 5 read its steps in another build with line tables, because the case's library
carries none. The size ledger now writes the case's frames record beside its explain document
(`frames-pico-client-coop-nostd.json.gz`, `size_ledger_gate.frames_bytes`): every function's and
every inlined call's code range, with the call's line and the file and first line of the copy.
Each byte of a body is given to the deepest frame that holds it, and each inlined call (one
`.debug_info` entry, however many ranges) is a node of the body's inline tree. That reads the
case's own lines, and in particular how many copies of one function a body carries.

What it shows in the four bodies this lane takes (bytes of the case, all areas of the body):

| body | bytes | what the frames show |
|------|------:|----------------------|
| `TransportTimers::next_due_ms` | 1,067 | the earliest of three `Option<u64>` taken by `[a, b, c].into_iter().flatten().min()`: 311 bytes of array iterator, `Flatten` and `min_by` fold, and 29 more for `chain().min()` in `read_link_due`; `lease_deadlines` 134 and `keepalive_deadlines` 184 inlined |
| `session_drive::service_due` (its `fire_due`) | 1,355 | `lease_deadlines` 112 and `keepalive_deadlines` 199 inlined again: the wait and the check each carry a copy of the same two readers |
| `UnicastLink::input` | 1,579 | six products `ms * 1000` (18 to 22 bytes each, with the saturating add after) at the deadlines it sets; `wake_at` inlined twice (121 and 41) beside its own out-of-line body (136); `walk_on` inlined four times (155, 35, 31, 31) beside its out-of-line body (155); a derived `PartialEq` for the Close test (20) |
| `drive::fragment_in_place` | 3,186 | the Router's `stage` (the arena's append, the chain's last SN) compiled twice in the one inlined `drive_open_chain` (156 and 128), once on each of the first fragment's and the continuation's paths |

## 3. The steps

| step | rows (`base-transport.md` 1) | what | expected (transport) | receive Ir | commit |
|------|------|------|---------:|------------|--------|
| CT1 | T5 | the earliest timer by two-word compares: one helper `earlier(a, b)` of two `Option<u64>` instants (the one present, or the least; never an absent one, which `Option`'s own order puts first) answers `next_due_ms` and `read_link_due` | -260 to -290 | lower: no iterator per wait | "Take the earliest timer by compares" |
| CT2 | T5 (B2) | the link's two deadline readers, `lease_deadlines` and `keepalive_deadlines`, one out-of-line body each, read by the wait and by the check | -200 to -280 | none: both readers run only when a held reading no longer holds (`ReadUnder`), never at a step between | "Read the link's two deadlines in one body each" |
| CT3 | T1's host lines, the face's link life | the link's times converted to microseconds once where the link is built (`TimesUs::of`), the wake read once per input after the machine moved, and the walk past an endpoint one body for the five arms that take it | -250 to -380 | lower on a deadline set (no product); an input that moves nothing (`Tick` on an up link) does the same work | "Count a link's times in microseconds once" |
| CT4 | T4 | the fragment's staging one out-of-line body for both paths of the drive | -80 to -120 | none per sample: a fragment is the cold path; one call per fragment | "Stage a fragment's payload in one body" |

Together -790 to -1,070, which leaves the row at 25,990 to 26,270 (1.863 to 1.883): still over its
ratchet by 890 to 1,170. Section 5 names what closes the rest.

### 3.1 What the tests hold

- CT1: `transport_timers::tests::the_earlier_of_two_instants_is_the_present_one_or_the_least`
  (new; red if an absent instant is read as the earliest, as `Option::min` would, or a present one
  is dropped; its CONTROL is `Option`'s order). The behaviour of the wait is held by
  `bundle_tests::link_stamps::a_step_is_told_the_due_the_timers_hold` and
  `a_duty_armed_after_a_check_is_in_the_next_steps_due` (unchanged).
- CT2: no new branch. `bundle_tests::link_stamps` (the lease's and keep-alive's wakes and checks)
  and the tokio runtime's `session_keepalive_tx` and `session_fsm_lease_deadline` hold the
  readers' answers.
- CT3: `link_life::tests::times_too_long_for_microseconds_saturate_where_the_link_is_built` (new;
  red if `TimesUs::of` wraps or a deadline is counted on the millisecond scale; its CONTROL is the
  conversion of times that fit). `every_answer_names_the_lifes_next_look_as_wake_at_reads_it` holds
  the wake read once (each answer's wake is `wake_at` at the input's time), and the rest of
  `link_life::tests` hold the walk and every deadline.
- CT4: no new branch. `reassembly_dispatch::tests` hold the stage on both paths:
  `an_arena_that_refuses_a_first_fragment_it_admitted_ends_the_chain` and
  `an_arena_that_refuses_a_later_fragment_it_admitted_ends_the_chain` (the stage's refusal on the
  first fragment's path and on the continuation's), `capacity_overflow_aborts`, and the chains
  staged and handed up (`a_lent_chain_stages_what_its_filler_wrote`,
  `an_own_chain_stages_what_its_filler_wrote`).

## 4. Candidates read but not built

| candidate | where | bytes the frames show | why not yet |
|-----------|-------|----------------------:|-------------|
| one dial readied per input | `UnicastLink::input`: `dial_row` inlined six times (21 to 27 each) | about 150 | after CT3 lands: with `walk_on` out of line two of the copies leave, and the rest is a choice of the arms' shape that the frames of the new build should be read for first |
| the two classes' limits in one pass | `record_established_at`: `settle_tx_limits` 425, of it `batch_mtu_for` 270, the loop over two reliability classes written out | 100 to 200 | establishment runs once; the loop's body is unswitched on the peer's caps (the comment at `batch_mtu_for`), so the cut needs a build to see |
| the kernel's fields written in place | `init_core`: two 122-byte `ptr::write` and one of 30 | 100 to 150 | which fields they are needs the build with names; it is the sessions area's `write_fields!` |
| a datagram peer's address compared as stored | `datagram_peer::admit`: the derived `SocketAddr` equality 98 | 50 to 80 | driver-adjacent; the stored form of the peer's address is the driver's |

## 5. What is left, to the ratchet and toward zenoh-pico

- **B3c and B3d** (`base-transport.md` 5.3): read on the case in section 6. B3c is declined (its
  slot pool does not exist, its record is 125 bytes here, and the main session ruled the seam's and
  the lease's SAFETY argument's change not worth -100 to -170); B3d is built (6.4), -180 to -250.
- **B4b** (`base-transport.md` 5.3): built in its corrected form on main (`a39de26253`,
  `base-transport.md` 5.7); the line this list carried was the uncorrected one.
- **S-SCE** (`base-transport.md` 3): the statechart runtime's share, 4,608 bytes of this area
  (`engine.rs` 2,470, `microstep.rs` 969, `tables.rs` 429, `event_queue.rs` 357, the rest).
  Read again by body in section 7: the copies per machine beyond the first are about 1,100 bytes,
  not 1,900; the request to the SCE session is written there.
- **A ruling asked (R-1)**: `wz_session_core::tx_buf` (1,104 in 26 bodies) is the write buffer's
  primitives (append, reserve, truncate, as zenoh-pico's `_z_wbuf_*` in `src/protocol/iobuf.c`,
  which the ledger places in language) and the VLE writer (as zenoh-pico's `_z_zint*_encode`,
  codec). By the D9 principle its buffer half is language and its VLE half codec; that is a ledger
  rule, the owner's or main's to rule, not a step of this lane. Ruled yes by the main session
  (2026-11-28) and built (8.1). It is an attribution, not a size gain.
- **T10 and T11** (`base-transport.md` 1, `docs/size/steps/size-steps.md` TS-5): the declare, push and interest
  writers written inside the dispatch, an area move to codec.

Sessions (49,263 against 27,508) are not read by this lane yet; after the transport row is under
its ratchet they are its next subject.

## 6. B3c, B3d and B4b read on the case

Read on the inline frames of `cd4e64b41a` as section 2 reads them (each byte to the deepest frame
that holds it).

### 6.1 B3c, declined: its premise does not hold

Declined by the main session (2026-11-28): -100 to -170 bytes against a change of the driver seam
(a send that hands the slot back) and of `TxLease::pick_up`'s SAFETY argument, which moves from the
lent record to the stage. Not pursued; what follows is the reading it was declined on.

5.3 placed B3c after "the cooperative link's slot pool (driver area)". No branch holds one:
`driver-diet-1128`'s tip `4f1eae4c54` is an ancestor of `cd4e64b41a`, and its steps (a closed
link's driver entries out of line, its receive entries inline, its own send type) changed no slot
contract. A lent slot is the link's from `tx_slot_send` on and goes back to its pool once its bytes
are written (`BoxedLinkDriver::tx_slot_send`, `link.rs`), which is why a frame asks for its slot
again. A slot kept across frames is a driver method that sends and hands the slot back to the
session, possible where the stream writes the frame whole before the send returns (the zenoh-pico
preset, `tx-stream-owed` off) and forwarded by every driver that wraps another: a change of the
driver seam (ARCHITECTURE 9.1), not of this area's form.

What the case carries of what B3c would take out:

| part | bytes | stays because |
|------|------:|---------------|
| the holder record (`LentRecord`): `write_n_msg` 66 (`with_batch_holder`'s own 12, `holds` 7, two `take` 34, `hold` 13), `flush_conduit` 22, `LinkTx`'s drop 37 | 125 | see below |
| the lend per frame in `write_n_msg` (the call of `lease_on`, its `None` test; 5.1) | about 55 | the driver contract above |
| `TxLease::acquire` 123, the driver's `tx_slot_acquire` 146 and 127 | 396 | the handshake's and the fragments' lends |

The record names a fact the stage names too only where one link carries the session. Where links
aggregate, it is how a leaving link finds the slots it lent (`move_lent_batches_off`) and how a
link's drop gives back a slot a session left held (`impl Drop for LinkTx`); in every build it is
the SAFETY argument of `TxLease::pick_up` (the record says the slot is still lent). Taking it out
under one link moves that argument to the stage and needs the session's drop to give the slot back
through its link: a change of an unsafe contract, which this lane cannot check without a build.
Were the driver method and the one-link record both built: -100 to -170 here, not 5.3's -250 to
-500, which read the threaded build before B3b took the lease's copies.

### 6.2 B3d, built

Built as `fix(session-core): Admit a fragment chain on its first fragment's write` (section 6.4
has what it does and what its tests hold). The reading it was built from:

What the case carries of the counting pass: `try_encoded_len` 93, `CountTxBuf`'s `append` 20 and
`append_byte` 23, `emit_fragments_encoded` 152 (142 its own: the count's call, the SN given back,
the chain's call with the frame's `FrameEmit` copied).

The form: `write_fragment` answers the length of the message it cut from (the bytes' length, or
the position the encoder's run reached, which is the whole message, since the encoder runs to its
end whatever the window keeps); a plan measured by its first fragment
(`FragmentPlan::measured_by_first`) cuts the first span as every message past one chunk is cut
(one chunk, more to follow) and is told the length after that write (`measure`); the first
fragment is admitted between its write and its emit, and every end of the first fragment gives the
frame's SN back, nothing of the message having left. The PastMtu arms of `write_n_msg` call the
chain with the encoder, and `emit_fragments_encoded` goes.

What 5.3's premise left out, and why it is not built in this round:

- The chain asks three things before its first byte, not one: the reassembly cap, the probe's lane
  (`tx-probe`) and the first fragment's credit (`tx-fragment-credit`, which has no give-back).
  All three move into the first fragment's admission, in that order, so a message past the cap
  spends no credit, as now.
- An encoder's refusal of a message past the budget reaches the chain from a window's slot
  (`write_n_msg`: "an encoder's refusal in a window's slot takes the oversize path"), where the
  count answers it as the encoder's (`SendWireError::Codec`). Without the count it surfaces at the
  first fragment's write, which the lend-only arm answers as want of a slot (`NoTxSlot`, counted).
  Keeping the answer is a branch (a first fragment's refusal other than for room is the encoder's)
  whose test needs a push its writer refuses only past the budget; the lane could not name that
  input without a build.
- A lend-only first fragment its link lends no slot for keeps, today, the SN the frame minted
  (`return Err(refused)` before any reserve): a gap of one in the reliable ring, which every other
  refusal before a byte leaves avoids. The corrected form gives it back; a behaviour fix to rule on
  with the step.

Expected -150 to -220 here, receive 0, and a chain runs its encoder once less (the cold send). The
tests it carries: the measured plan cuts as the plan of the known length; the first fragment's
write answers the whole message; a chain past the cap leaves nothing, spends no credit and gives
its SN back; a first fragment with no slot gives its SN back (a test link that grants one slot);
the encoder's refusal answered as the encoder's. The group's chain (`multicast_tx.rs`,
`try_encoded_len` then `FragmentPlan::new`) is the same seam and takes the same form in the same
step.

### 6.3 B4b and what is left of the fragment path

B4b is on main in its corrected form (`a39de26253`, `base-transport.md` 5.7). `fragment_in_place`
(3,186) still carries two copies of the Router's `stage` (156, 128; CT4 takes them),
`chain_admits` (100, 19) and `end_slot` (41, 39), and five of `session_drive.rs` line 431's
`event` (21, 21, 17, 20, 17). After CT4 the largest pair left is `chain_admits`; it is read on the
new build before a step is named.

### 6.4 B3d as built

- `frame_encode::write_fragment` answers `Result<usize, CodecError>`: the length of the message it
  cut from (the bytes' length, or where the encoder's run reached); the stop fragment reads none of
  it and answers its span's end. Its check now also refuses a fragment that says more follow over a
  message that ends at or inside it (`BufferOverflow`), which is what makes a span cut before the
  length is known safe.
- `FragmentPlan::measured_by_first` (`new(usize::MAX, ..)`) and `measure(len)`;
  `FragmentSpan::fragments_after(len)` for the probe's lane test.
- `TxRoute::emit_fragment_chain(batch, body, emit)`, without `body_len`: the first span is taken
  before the loop and sent with the frame's `FrameEmit` as its admission; `TxRoute::admit_chain`
  asks the cap, the probe's lane (`tx-probe`) and the credit (`tx-fragment-credit`), in that order,
  between the first fragment's write and its emit; every end before the first fragment leaves
  gives the SN back once. `emit_fragments_encoded` is gone; both PastMtu arms of `write_n_msg` call
  the chain with `FragmentBody::Encoded`.
- `send_fragment` lends its slot itself (`lease_on`, `write_fragment`, `admit_chain`,
  `emit_on_link`) and no longer through `send_lent` and a `LentWrite` closure: an admission between
  write and emit is not the writer refusing its slot. `send_lent`, `send_lent_on`'s first arm,
  `LentWrite`, `lent_write` and `Lend` narrow from `any(lowlatency, fragmentation)` to
  `transport-lowlatency`. The admission is a direct call with `Option<&FrameEmit>`, not the
  `&dyn Fn` of 6.2: a call through a register needs a stack contract rule in every image's bound,
  and the admission's facts are all in the frame's emit record.
- A write refused for another reason than room is the encoder's: `Codec(why)` in both profiles
  (the heap profile answered the same through its heap retry, and no longer counts it as a short
  slot). A later fragment that does not leave ends the chain in both profiles, where the heap
  profile's `?` returned without the stop marker or the SN back (unreachable there: a heap fragment
  refuses only for its encoder, which the first fragment already ran).
- The group's lent chain (`multicast_tx_emit_lent`) is measured by its first fragment too: a
  refusal for room is `DatagramTooSmall`, any other `Unencodable`.
- `deploy/stack_call_contracts.json` `lent-write`: its why no longer names the fragment. A separate
  commit before it moves the rule's anchor to `transport_tx.rs` (`write.write_lent(slot.frame_mut())`),
  where `send_lent_on` has been since `3f987e06e9`; the rule named `session_actions.rs`, which no
  longer holds the call, so the gate's anchor check refuses it on this tree.

Tests, each with the change that turns it red:

- `frame_encode::qos_wire_tests::a_plan_measured_by_its_first_fragment_is_the_plan_of_the_known_length`
  (new; both forms, with and without `ext_qos`, lengths 1 to 150 at an `mtu` of 40): a measured first
  span cut otherwise than one chunk with more, `write_fragment` answering the bytes it kept, the
  `span.more` arm of its check dropped (a message of one chunk sent as an unended chain), or
  `fragments_after` counting otherwise than the plan cuts.
- `bundle_tests::chain_cut_without_a_stop_fragment::a_first_fragment_is_written_in_the_slot_its_frame_was_lent`
  (`CuttingLink` counts its grants): `RoomLent::keep` taken out of the frame's past-the-budget
  answer (the first fragment's own ask refused, nothing of the chain left). It was
  `a_first_fragment_with_no_slot_gives_the_frames_number_back`, whose first fragment found no slot
  after its frame's; since the first fragment is written in the frame's slot no chain reaches that
  end with a lent frame, and the first-fragment `unmint` (defect 6.2) is held by the cap test below.
- `bundle_tests::chain_cut_without_a_stop_fragment::a_chain_past_the_reassembly_cap_leaves_nothing_and_gives_its_number_back`
  (new): the cap taken out of `admit_chain` (the chain leaves) or the `unmint` removed.
- `bundle_tests::lent_window::a_put_past_its_key_bound_in_a_window_is_refused_as_its_writers` (new,
  with `transport-fragmentation`): `send_fragment`'s arm for a refusal that is not for room removed
  (answered `NoTxSlot` and counted) or the SN kept. This is the input the main session asked for.
  Read off the push writer (`lent_push::write_push` and its `Head`): it refuses for room only with
  the slot's `BufferOverflow`, and refuses a field past its bound (`LengthOutOfRange`) before it
  writes a byte, whatever the room. No push is refused only past the budget with another error; the
  push that reaches the chain with its writer's refusal is one with a field past its bound in a
  window, where `write_n_msg`'s `Err(_) if in_window` takes the oversize path.
- Held unchanged: `lent_slot_send` (tokio) on the chain byte for byte, a pool that runs dry, a short
  slot and an abandoned chain; `layer3_reassembly_tx`'s SN given back for the cap and for an empty
  credit; `multicast_tx`'s `the_lent_emit_is_the_heap_emit_byte_for_byte` and
  `a_buffer_too_small_for_a_datagram_sends_nothing`.

Expected on the client case: `emit_fragments_encoded` 152, `try_encoded_len` 93 and the count
buffer's `append` 20 and `append_byte` 23 go (the chain was the count's only caller there: the
case's frames hold no `encoded_len`); the fragment's `LentWrite` body (669, `write_fragment`
inlined) moves into `send_fragment` with the lend's few calls (+20 to +40); the first fragment's call,
the admission and `measure` add +40 to +70. Together -180 to -250 bytes: transport -90 to -130,
codec -93 and language -43 (after R-1's split). Receive Ir 0 (the send path only); a chained send
runs its encoder once less.

## 7. S-SCE: the request to the SCE session

Read on the same frames: the bodies whose file is SCE's Rust runtime
(`vendor/sce/backends/rust/runtime/src`) are 4,895 bytes, and 259 more are inlined into wz bodies
(`turn_slot_engine` 102, `zp_send_keep_alive` 36, the rest under 25 each). Three machines are
built: `SessionFsmUnicastPolicy`, `UnicastLinkPolicy` and `ReassemblySlotPolicy`.

| per-machine body (`engine.rs`) | copies | bytes | beyond the first |
|-------------------------------|-------:|------:|-----------------:|
| `run_turn` | 3 | 156, 156, 156 | 312 |
| `new_in_place` | 3 | 121, 121, 111 | 232 |
| `process_event` | 2 | 164, 164 | 164 |
| `initialize` | 3 | 66, 66, 66 | 132 |
| `execute_transition_content` | 3 | 80, 44, 48 | 92 |
| `queue` | 2 | 67, 70 | 67 |
| `store` | 2 | 57, 57 | 57 |
| `enter_state` | 2 | 136, 44 | 44 |
| total | | | **1,100** |

One body already, whatever the number of machines: `run` 664, `enter_states_from_rows` 544,
`take_event` 467, `select_transition_from_rows` 447, `exit_active` 235, `exit_states_from_rows`
191, `pop` 84, `entry_path` 80, `open_turn` 73, `exit_interpreter` 71.

**The request.** The per-machine bodies differ in the policy's constants (the workspace's length,
the tables' address, an event's id), not in their steps. SCE generates each as one body over the
engine's core reached as the trait object `run_turn` already hands `Turn::run` (its ADR 0135),
with the machine's constants as a `'static` description the generated code passes, and keeps per
machine only what is typed by the machine: the conversion of its event and the binding of its
payload. The families are those of the table; `new_in_place` writes constants but for the policy,
so its per-machine part is the policy's write. It saves up to the 1,100 bytes of copies beyond the
first, all in this area (-1,000 to -1,100 on the row), at a pin move. Receive Ir 0: the sample's
path tells no machine an event, and a reassembly slot's turn is the fragment's cold path.

This corrects `base-transport.md` 3, which counted all of the copies (about 1,900) and a share of
the shared bodies (-2,000 to -2,900): with CT1 to CT4 the row would be about 24,900 to 25,270
(1.78 to 1.81) after S-SCE, at its ratchet and not under 1.5. Below that are the shared bodies'
forms, SCE's to read (`take_event` 467 and `run` 664 the largest).

## 8. R-1 as ruled: the write buffer's two halves

The ruling places `wz_session_core::tx_buf` by what zenoh-pico counts the same work as. On the
case's frames (deepest frame, 945 of the explain document's 1,104) its lines are: the codec's
byte writes into the buffer (`SceSink::write_u8` 252, `write_bytes` 251), `TxSink::new` 163,
the buffers' appends and reads 64, the message writer's dispatch (`write_body`, `write_wire`)
114, the count (`try_encoded_len`) 37 and the VLE writer (`write_vle_u64`, `write_vle_u32`) 49.

The ledger places bytes with a source line by their file's owner (`size_ledger_gate.py`; its
`names` rules place only bytes of no line), and the VLE writer is a method of the
`SceSink` impl whose byte writes are buffer primitives. So the split is a module boundary:
`tx_buf` keeps the buffers and the sink's byte writes, placed in language as
`src/protocol/iobuf.c` (`_z_wbuf_*`) is; a submodule `tx_buf::encode` takes the message
writer (`WireWrite`, `wire_body`, `write_body`), the count and the VLE writer's body (the
impl's `write_vle_u64` a forward to it), placed in codec as `src/protocol/codec.c`
(`_z_zint64_encode`) and `src/protocol/codec/network.c` are. The `tx_buf` paths stay by
re-export. The area rows move by attribution: transport down by about 1,100, language up by
about 950, codec up by about 150, which the main session's reading of the rows takes.

### 8.1 R-1 as built

- `tx_buf/encode.rs`, the private module `tx_buf::encode` whose items `tx_buf` re-exports, so every
  caller's path stands: `WireWrite`, its blanket impl, `write_body`, `wire_body`, `encoded_len`,
  `try_encoded_len` and their three tests. `deploy/size_ledger.json`: `wz_session_core::tx_buf`
  language, `wz_session_core::tx_buf::encode` codec. `deploy/stack_call_contracts.json`
  `tx-encoder`: file `tx_buf/encode.rs`, then with the callee `tx_buf::encode::wire_body`, which
  SND-2c deleted.
- Not moved: the VLE writer's body. The sink's `write_vle_u64` stays the one out-of-line body, in
  `tx_buf`. Made a forward to a body in `encode`, the forward would be inlined at every encoder's
  VLE write and the frames would place each call's bytes in the forward's file (language) and not
  the encoder's (codec): more codec bytes moved to language than the 49 the body holds, and an
  inline family at every site (`deploy/inline_copies.json`). The VLE's encoding is already the
  codec's, in SCE's runtime (`codec::encode_vle` under `write_vle_inner`); what the sink holds is its
  entry, as zenoh-pico's buffer holds the writes its codec calls.
- Expected rows on the client case (explain document of `cd4e64b41a`): `tx_buf`'s 1,104 bytes leave
  transport; about 950 go to language (the byte writes 503, `TxSink::new` 163, the appends and reads
  64, the VLE entry 49 and the rest) and about 150 to codec (`write_body` and `write_wire` 114,
  `try_encoded_len` 37 of its own lines, and the symbol-placed `write_wire` 10 and
  `try_encoded_len` 4). B3d then takes `try_encoded_len` and the count out of that case. Language
  stays a WIN where it is one; the API case's language ratchet (1.2217) has room: its reading of
  2026-11-28 is 50,995 against the row's 72,672, and `tx_buf` is 2,235 there.

## 9. Sessions: the bodies assigned to this lane

The main session assigned the lane two owners of the sessions area, `wz_capi_coop::engine`
(13,155) and `wz_capi_coop::engine::direct` (5,512), in this order: the open's cold `Result` and
`Option` plumbing in `assemble`, `lend_session`'s writes and `byte_cells_of`, and
`live_on_link`'s copies; `decide_put` stays inline on the put path. The branch merged main
`7dad16d25f` and open-next `678711c280` (N5a writes the lend in place, N5b writes the engine's
state where its lock keeps it) before any of it was touched.

No frames record of the merged tip exists: the reading is the frames record of `cd4e64b41a` (the
size ledger's `frames-pico-client-coop-nostd.json.gz`) and the shipped library it was read from
(`libwz_capi_pico.so`, whose symbols and ranges match the record), read again against the code
after N5a and N5b.

### 9.1 The open's refusals: what the plumbing was

Of `assemble`'s 3,681 bytes, about 950 were frames of `Result` and `Option` methods. The
disassembly says what they are: copies of an `OpenError`, which is 104 bytes, because three of its
variants hold an `EndpointRefusal` and an `EndpointRefusal` keeps the endpoint's text
(`LocatorText`, `MAX_LOCATOR_LEN` 64). Each step that reserves memory called a cold maker
(`lend_refused`, `lend_exhausted`, `heap_refused`) that wrote an `OpenError` into a slot of the
open's frame, and the `?` after it copied the 104 bytes into the place the open returns, about 85
to 95 bytes of code a site; LLVM did not elide the copy (the maker's slot is shared by the sites).
The map of `lend_session`'s `Result` (205) and its branch (65) are gone with N5a; the copies at the
entropy's cell, the rooms' place, the waits' room and the runtime's span were left.

### 9.2 Steps landed

| commit | step | what it did | what its tests hold |
|---|---|---|---|
| `58c6b46d91` | S1, the open's reservations refused as the arena refuses | `impl From<ArenaRefused> for OpenError`; `lend_exhausted` and `heap_refused` answer `ArenaRefused` and are made in line; `lend_refused` is gone (`map_err(ArenaRefused::Lend)`, as `lend_session` already wrote it); every reserving step of `assemble`, `from_config` and `open_links` (`wz_on_use`) answers the arena's refusal, and its `?` makes the open's refusal of its arena in the place the open returns | wz-capi-coop `tests::the_opens_refusals_of_memory_are_the_values_its_steps_answered` (red if `lend_exhausted` or `heap_refused` builds another refusal or size, or if `From` answers an arena's refusal as another of the open's or changes it: a lend's, the heap's and `TooLarge`); the refusals of the open by `tests::arena` (`Some(OpenError::Arena(ArenaRefused::NoMemory { .. }))`, `Limit`), `open_source`'s `TooLarge` and `tests/engine_rows.rs`'s heap refusal, unchanged |

**Expected of S1, not measured.** On the client case, the four sites lose the copy of 104 bytes
(about 85 to 95 bytes of code each) and gain the arena's refusal written in place, three to six
stores (15 to 35 bytes); the three cold makers' bodies (20, 27 and 39 bytes, at 16-byte
alignment) go. Together -250 to -400 in `wz_capi_coop::engine` (sessions); more on the API twin,
whose build reserves the connectivity plane's place and the admission's rows with the same
refusals. Receive Ir 0 and the open's Ir 0: only a refused open takes a changed path.

### 9.3 Declined on their premises

- **`lend_session`'s writes (391).** 228 of them are the region's description written by
  `place_seqs` (`bounded.rs`), unrolled by LLVM over the description's constant lines: per line a
  `lea` and the sequence's base, then its length and room as one merged 64-bit store
  (`movabs`, `mov`). A loop would carry the same facts as data (a `SeqPlace` a line) beside its
  body; the length's zero is already merged into the room's store. The rest are the key arena's
  handle (`join_keys`, 35, and `over`, 48) and the lodgings' heads (69), each written once. No
  form takes them out at a smaller size; they go only with N6's offsets (open-next 3).
- **`byte_cells_of` (284).** Its lend is out of line since open-next's N1 bytes (`5af56285f1`:
  `TableLender::cell_spans` is `#[inline(never)]` and `Arena::cell_spans` is written into it);
  what is left at each table of buffers is the call and `CellSpans::table`. The figure is of the
  base before it.
- **`live_on_link` (11 copies, 230).** Each copy is the hold's call (`hold_dial`), its `None`
  test and its drop's call, 5 to 50 bytes, the least a hold that runs `f` in the operation's own
  body can be; out of line, `f` would be called through a pointer, a stack contract rule in every
  image and an indirect call on each operation. The other families of the two owners with more
  than one copy are smaller still (`within` 88 bytes beyond the first copy, `let_go` 75,
  `drop_pump` 65, `tables_mut` 53, `dispatch` 38), each on the read or the put path.
- **`KeyFacts::of` (two copies, 341 and 268).** One is in `declare_subscriber_on_wire`, the
  other in the receive's `event` (`hand_lent_push`, `pinned::new`, `from_origin`): out of
  line, every Push would pay a call. Not taken.

### 9.4 What is left: the size of the open's refusal

The frames hold about 2,650 bytes of plumbing typed by `OpenError` or `TransportRefusal` on the
client case at `cd4e64b41a`: `assemble` about 1,020 (270 taken by N5a, the copies of 9.1 by S1),
`z_open` 172, `open_links` 358, `write_into` and `write_text` 189, `begin_initiator` 306,
`place_link_session` 79, the zid's makers 112. What remains of it is mostly the same copy: a
104-byte refusal moved at each `?`, kept that large by the endpoint's text. The C ABIs answer a
refusal with a code and never read the text (`EndpointRefusal`'s own comment); the text is read
by `Display`, the Rust API and tests. A refusal that names its endpoint by the place of its text
(the role and the row of the config's endpoints) and leaves the text where the config keeps it
would make each of those copies one of about 16 bytes: an estimated -800 to -1,200 on the client
case, in sessions and transport. It changes `wz-runtime-coop`'s `EndpointRefusal`, read by
`wz-capi-core`, `wz-session-mcu` and the tokio runtime, and what a refusal tells a program that
prints it: a ruling for the main session, not a step of this lane.

### 9.5 The ruling on 9.4: a refusal names its endpoint by role and row

The main session ruled on 9.4: a refusal names its endpoint by its role and its row of the config
(a small id) and not by a copy of its text; the text is read where it is needed, at the door that
reports the refusal, from the config row it came from; the C ABIs' result codes and the text a
refusal reads as stay what they were, byte for byte; `wz-runtime-coop`'s public `Display` may
change its form, and every field a reader had is kept, by reference. The branch merged open-next
`db3f03a72d` (its merge of main `7dad16d25f`, already merged here) before the steps below.

What the doors report, read before the steps: the C ABI over this engine reports a refused open by
a code alone (`wz-capi-pico`'s `coop_open_refusal` matches the refusal's kind and never reads its
endpoint), so its reported text is none, before and after; the codes are held by a test. The one
reader of the text is a Rust program that prints a refusal: it reads it now through the config it
opened the session with (`CoopConfig::endpoint_text`) and `EndpointRefusal::reads_as`, which
writes what the refusal's `Display` wrote when it held the text, the text cut at the last whole
character within `MAX_LOCATOR_LEN` bytes and then the reason, held by the old literal texts.

| commit | step | what it did | what its tests hold |
|---|---|---|---|
| `2bc0276f88` | R1, a dial's caller names the endpoint | `dial::begin`, `LinkSupervisor::begin_dial`, `TransportState::begin_dial`, `dial_row` and `open_group` answer the `Refusal` (why) and no `TransportRefusal`: they are handed a text and not told which endpoint it is; the dial role (`DirectSlot::dial_row`, `Core::dial_endpoint`), `attach_face` and `group_joining` name the endpoint in the refusal they make; `LinkPlan::refused` is gone | wz-runtime-coop `faces::tests::a_dial_begins_at_an_address_or_refuses_a_name_it_cannot_reach` and the two dial-in-flight tests (red if `begin` answers another reason than `dial_step`'s); wz-capi-coop `tests::a_dial_refused_at_once_names_its_endpoint_and_its_cause`, `tests::group::a_group_endpoint_read_as_no_group_is_refused_by_its_reason` |
| `c290971052` | R2, the refusal by row | `EndpointRefusal` holds `EndpointAt` (`Unnamed`, `Dial(row)`, `Listen(row)`, `Group(row)`, `Named` for an endpoint the program named to `attach_face`) and is `Copy`; `reads_as(text)` gives a `RefusalRead` that prints the old form; `Display` of a refusal alone names the row (`endpoint 1 to dial: no answer in time`), and `Refusal` and `EndpointAt` have their own; `CoopConfig::endpoint_text` reads a row of the config; the open names a text longer than a row by its row of its list (views then strings, each role from 0); the groups by their place, which is their row (joined in the config's order, joined again in place); `TransportState::endpoint_text` and `walk_refused` are gone, and `cells_exhausted` and `dialled` read no text | wz-runtime-coop `transport::tests::a_refusal_reads_as_its_endpoints_text_to_a_rows_length` (red if `RefusalRead::fmt` cuts elsewhere or writes the separator for no text), `a_refusal_names_its_endpoint_by_its_row_and_holds_no_text` (red if a port is named as a dial, the roles of `of_role` swap, or the refusal holds a row of text); wz-capi-coop `open_source::tests::a_refused_text_is_named_by_its_row_of_its_list` (red if the rows are counted per part of a list or across roles), `tests::an_endpoint_refusal_reads_as_its_endpoint_and_its_reason` (the old literal texts, through `reads_as`), and each open's refusal read through the config (`read_through`) as its old text: `a_dial_refused_at_once_names_its_endpoint_and_its_cause`, `an_endpoint_text_longer_than_a_row_is_refused_by_name` (with `attach_face`'s `Named` read with the caller's text), `a_build_without_the_udp_listener_refuses_a_udp_endpoint_to_listen_on` (`listen` without `udp-listen`), `a_build_without_groups_refuses_a_session_that_joins_one` (no `group`), `tests::group::a_group_the_stack_does_not_join_fails_the_open_by_name` (`group`, `app-transport`, `threads`); wz-capi-pico `coop_open_refusal_tests::a_refused_endpoint_is_a_failed_transport_whichever_it_names` (the code of each endpoint refusal, every row) |
| `30f7dc48fc` | R3, the walk keeps a `TransportRefusal` | `WalkRefusal` and `WalkCause` are gone: the walk over the endpoints, the slot of a direct face and the round's `last` keep the `TransportRefusal` itself, which names its row (`TransportRefusal::unreachable`, `EndpointAt::from(&DialEndpoint)`); a handshake's refusal is kept as raised (every one of that path names its endpoint already or names none); `walk_ended` is one cold function generic over nothing, where it was one per engine type | wz-runtime-coop `transport::tests::a_walks_refusal_is_the_unreachable_endpoint_by_its_row` (red if a dial's row is named as a port's, or the refusal holds a text); the walk's end by every open refused at its dial above |

**Expected, not measured.** On the client case (`pico-client-coop-nostd`): R1 -70 to -160
(`begin`'s refusal is a 24-byte `Refusal` and no call of the text's copy; the dial role keeps the
reason with no match over a 104-byte value); R2 -500 to -900 (`EndpointRefusal::new` and its cut
loop go, the walk's end reads no row, `cells_exhausted` and `dialled` read no text, and every
copy of an `OpenError` or a `TransportRefusal` at a `?` moves about 40 bytes, not 104); R3 -80
to -200 (the matches of `WalkRefusal::of` and `refused`, and the per-engine copies of
`walk_ended`). Together about -650 to -1,250, in sessions and transport. More on the API twin,
whose build adds `attach_face`, the listen rows and the groups, each a site that moved a text. The
`Display` and `RefusalRead` bodies are linked only into a program that prints a refusal: none in
the C library. Receive Ir 0. The open's Ir: one argument more per endpoint written (the row), a
few Ir an endpoint; only a refused open takes another path.

**What sets the size now.** On a 64-bit target an `EndpointRefusal` is about 40 bytes: `EndpointAt`
16 (a row is a `usize`, the index type of `DialEndpoint` and the session's texts) and `Refusal`
24, which `GroupLocatorError`'s `&'static str` keys (`BadValue`, `KeyNotCarried`) set. An
`OpenError` is no smaller than its arena's refusal either (`ArenaRefused::Lend`'s `LendRefused`,
about 24). Rows of `u16` would take 8 bytes off each refusal and cost a conversion at each site
that names one; a key of `GroupLocatorError` held as a small enum would take `Refusal` to a few
bytes. Neither is taken here: the first is a measure for the main session's next reading, the
second is `wz-session-core`'s group grammar, outside this lane.
