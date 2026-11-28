# Migration lane client-transport: the client case's transport area back under its ratchet

Status: the reading and four steps built (CT1 to CT4). Nothing here was built, run or measured by
this lane: every byte figure of a step is an **estimate** read off the case's own inline frames
(section 2), to be read on the size ledger's explain document of the case after the steps land.

The case is `pico-client-coop-nostd` at int-1128m `cd4e64b41a` (explain document of 2026-11-28,
pin `6a881c21dad1`): total 182,670 against zenoh-pico's 170,500 (1.071). Its transport area is
27,063 bytes in 155 bodies against 13,951 in 100 (1.940), over its ratchet of 1.7993 (25,102) by
1,961; sessions are 49,263 against 27,508 (1.791).

## 1. Why the row moved over its ratchet

The area grew by 4,446 from the reading before it (22,617) while sessions fell by 11,339: the D9
ruling (`size-steps.md` 8, item 6) placed seven session-core modules in the transport area as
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

- **B3c and B3d** (`base-transport.md` 5.3): the batch's slot held for the batch on a
  single-conduit lend-only link, and the chain's length read off its first fragment's run (no
  counting pass). -450 to -800. These two and CT1 to CT4 bring the row to about the ratchet
  (25,190 to 25,820); B3c needs the cooperative link's slot pool (driver area).
- **B4b** (`base-transport.md` 5.3, after B4a): the ingest one body. -200 to -400.
- **S-SCE** (`base-transport.md` 3): the statechart runtime's share, 4,608 bytes of this area
  (`engine.rs` 2,470, `microstep.rs` 969, `tables.rs` 429, `event_queue.rs` 357, the rest),
  of it about 1,900 in per-machine copies of three machines (`run_turn` 468 in 3, `new_in_place`
  353 in 3, `process_event` 328 in 2, `initialize` 198 in 3, `enter_state` 181 in 3): SCE's,
  -2,000 to -2,900, an SCE session and a pin move. It is the one step that takes the row under 1.5.
- **A ruling asked (R-1)**: `wz_session_core::tx_buf` (1,104 in 26 bodies) is the write buffer's
  primitives (append, reserve, truncate, as zenoh-pico's `_z_wbuf_*` in `src/protocol/iobuf.c`,
  which the ledger places in language) and the VLE writer (as zenoh-pico's `_z_zint*_encode`,
  codec). By the D9 principle its buffer half is language and its VLE half codec; that is a ledger
  rule, the owner's or main's to rule, not a step of this lane.
- **T10 and T11** (`base-transport.md` 1, `size-steps.md` TS-5): the declare, push and interest
  writers written inside the dispatch, an area move to codec.

Sessions (49,263 against 27,508) are not read by this lane yet; after the transport row is under
its ratchet they are its next subject.
