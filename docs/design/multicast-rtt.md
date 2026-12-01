# The multicast round trip: one receive a datagram (lane mcast-lane-1201)

Status: design and first steps, 2026-12-01, on `dff81b9d55` (origin/main). Scope: the multicast
`rtt` cells of the performance matrix (`docs/pico-perf-matrix.md`), where arm W (the pico ABI on
the cooperative engine, the release form without `std`) loses to zenoh-pico 1.10.2 on Linux:
batching off, 8 B, `rtt_p50` 14.37 us against 11.23 us (1.279 [1.069, 1.728]) and `rtt_p99` 1.361
[1.121, 1.944], every other multicast `rtt` row's point estimate 1.10 to 1.44. The figures below
are the main session's readings of `e359527c85`; nothing in this note was measured by the lane
itself, and the effect of each step is reasoned from those readings until the main session reads
the arm again (section 5).

## 1. Readings

**Send** (`opprofile`, one put over the group, net of the paced loop): W 2,506.4 Ir against P
2,389.2 (1.05). The send is not what the round trip loses: about 117 Ir a put, tens of
nanoseconds.

**Receive** (`subprofile`, a subscriber of the group, 8 B, callgrind at 1,000 messages a second):
W 7,247.8 Ir a message against P 3,526.9 (2.06). What W pays a datagram, inclusive:

| part | Ir a datagram |
|---|---:|
| the read's pump (`CoopEngine::pump`), all of it | 7,275 |
| the group's row turned (`group_turn`), of which the step (`step_group`) 3,743, the group's own walk 2,912 (its records 2,049) | 4,082 |
| the dial role's face turned for the session's bookkeeping, though it rests (`face_pass`, `row_turn`, `look`) | 1,307 |
| the wait gathered under the session's lock (`link_wait`) | 892 |
| the wait itself, a `poll` (`IdleWait::wait`) | 253 |
| the session's due read anew at each of nine releases of its lock (`Core::left_due_ms`) | 523 |
| the face table walked (`face_table::next_held`) | 477 |
| two `recvfrom` (the datagram, then one that finds none) | 137 |

zenoh-pico's read task pays 3,527 for all of it: one blocking `recvfrom`, the decode, the
subscriber's callback, about 200 of its executor.

**System calls** (`strace`, the same subscriber at 10,000 messages a second): the run of 2,000
messages made a `poll`, a `recvfrom` and a `recvfrom` that answered `EAGAIN` for each; the run
of 12,000 made 2,030 `poll` and one `recvfrom` for each message past them. zenoh-pico makes one
`recvfrom` a message in both.

## 2. Why

The engine already holds the loop zenoh-pico's read task is: `group::read_awaited` waits in the
group's own receive (one blocking `recvfrom` bounded by `SO_RCVTIMEO`), steps the datagram it
kept, and turns the session only at its due. `CoopEngine::link_wait` enters it only where the
wait it gathered names one entry, the group's input. A build with `threads` and `query` (the
shipped preset) gives every wait a second entry, the session's wake (`wake_beside`, an
`eventfd` on POSIX), which a get asked from another thread and the stop of the read task wake.
So the read never waited in the group's receive while that wake existed, and every datagram paid
the `poll`, the receive, a receive that finds nothing, and a whole turn of the pump: the gathered
wait, the dial role's face turned for the bookkeeping, the group's row's upkeep, and nine takes
and releases of the session's lock, each release reading the session's due anew. A round trip
pays that twice, once on each side, against the receive of a datagram zenoh-pico pays: about
3,700 Ir and two system calls a hop.

## 3. The structure

One receive a datagram, one hold of the session a record, the session's bookkeeping at its due:

- **R1. The read waits in the group's receive, the wake left out.** A wait whose one link input is
  a group's, with nothing beside it but the session's wake, is answered in the group's receive
  (`group::awaited_alone`); the wake stays only where the program moves the clock
  (`Core::wake_left_to_groups`). What the wake ended at once (a get another thread asks, the read
  task's stop, the close) is served when the receive's bound ends it, which is held to 100 ms
  (`group::WAKE_LEFT_MOST_MS`), zenoh-pico's default socket timeout, which bounds the same three
  there.
- **R2. The waiting read asks for its turn off the due word.** After each datagram
  `read_awaited` asks whether the session owes a turn of its own (`CoopEngine::read_owed`). It
  reads the session's due word (`SessionDue`), which the step's own release wrote, with no take of
  the session's lock, as a pass on the kept set reads it for a link's faces.
- **R3. No release for an event no plane reads.** The member a group's walk names ahead of each
  datagram's records (`IterationEvent::MulticastSource`) is noted and handed nothing, so the step
  keeps its lock across it (`direct::passed_over`): one release and one take fewer a datagram.
- **R4. A group's Push handed under the step's hold.** The record's hand let the step's lock go and
  took it again for the Push; the step's guard is now handed to the Push
  (`DirectSink::hand_push_held`, `CoopEngine::hand_lent_push_held`), which lets it go once, before
  the callbacks. One release, one take and one reading of the session's due fewer a sample.
- **R5. A frame's end that owes no drain keeps the step's hold.** The end of a frame let the lock go
  and took it again whatever it owed (`DirectSink::end_records`); a frame whose Pushes owe no
  settle and whose group queued no reply now ends under the step's hold. Each release reads the
  session's due again (`Core::left_due_ms`, about 47 Ir); after R4 and R5 a sample's datagram is
  released twice, before its callback and at the step's end, against four after R3.
- **R6. A delivery's calls pinned into rows left unwritten.** The `memset` of 106 Ir a message
  was not the keyexpr room: it was the empty `heapless::Vec` the subscribers' calls are pinned into
  (`PinnedSubscribers`, 100 rows of 16 bytes and a length: 1,608 bytes written whole by its empty
  value). The calls now go into `bounded::PinnedCalls`, whose rows are written only as a call is
  put; the subscribers' pin takes any `bounded::PinRoom`. A build of the shipped form
  (`capi-nostd`) holds no `memset` in `hand_lent_push_held` (read off its disassembly).

The send side's excess (117 Ir a put) is the put's own decision and walk (`put_on_faces`,
`decide_put`, `left_due_ms` at the put's release), a row of its own.

## 4. Expected effect

| step | Ir a received datagram (est.) | system calls a datagram | the round trip |
|---|---:|---:|---|
| before | 7,248 | 3 (`poll`, `recvfrom`, `recvfrom` `EAGAIN`) | 14.37 us p50 |
| R1 | about 4,050: the receive 140, the clock 36, the step 3,743, the ask about 130 | 1 | each hop about 3,200 Ir and two system calls less |
| R2 | about 3,950 | 1 | the ask takes no lock a putting thread waits behind |
| R3 | about 3,850 | 1 | |
| measured after R3 (main session) | 3,649.8, against zenoh-pico's 3,527.0 (1.03) | 1 | |
| R4 | about 3,560: a release with its due, a lock and its counted take fewer | 1 | |
| R5 | about 3,490: the same again at the frame's end | 1 | |
| R6 | about 3,385: the `memset` of 106 | 1 | |

Where the 12,000-message strace run shows that a fast stream already reached `read_awaited`
after its first 2,000 messages, R1 moves nothing for it; the slower stream callgrind read, and a
round trip's single datagram a wait, are what R1 is for. Which of the two the `rtt` cell's reads
took is not read; section 5 reads it.

## 5. Re-measure

- `env PICO_CMP_TRANSPORT=multicast bash scripts/pico-compare.sh subprofile`: the receive, Ir a
  message and its `strace`: one `recvfrom` a message, no `poll`, from the first message on.
- `env PICO_CMP_TRANSPORT=multicast bash scripts/pico-compare.sh opprofile`: the put.
- `env PICO_CMP_PERF_TRANSPORTS=multicast PICO_CMP_PERF_WORKLOADS=rtt bash scripts/pico-compare.sh perf 3 8,64,1024`.

## 6. Tests

| step | test | red when |
|---|---|---|
| R1 | `engine::group::awaited_alone_tests` (two) | the wake stays beside a group answered in its receive, one the program's clock needs is left out, another link's input is answered in the group's receive, or a wait with the wake left out keeps a bound over 100 ms |
| R2 | `tests::group::woken::a_waiting_reads_ask_for_a_turn_takes_no_lock` | the ask takes the session's lock |
| R3 | `tests::group::in_place::a_members_datagrams_let_the_steps_lock_go_for_no_event` | a sample's datagram lets the step's lock go for an event |
| R4 | `tests::group::in_place::a_members_push_is_handed_under_the_steps_hold` | a member's Push is handed as every other record, the step's lock let go and taken again |
| R5 | `tests::group::in_place::a_members_frame_of_samples_ends_under_the_steps_hold` | a frame's end lets the step's lock go whatever it owes |
| R6 | `bounded::pinned_calls_tests` (three) | the room takes a call past its bound, hands calls back out of order, drops an unwritten row or a call it handed out, or leaks one it holds |

The bound of R1 is reasoned, not measured: without it a quiet group-only session whose idle wait
is seconds long (the tests open members with 5,000 ms) would wait that long at a close or a stop of
its read task, where the wake ended the wait at once before R1.
