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
- **R4 (next). A group's Push handed under the step's hold.** The record's hand lets the step's lock
  go and takes it again for the Push (`DirectSink::record`, `CoopEngine::hand_lent_push`); handed
  the step's guard, the hand lets go once, before the callbacks. One release and one take fewer.
- **R5 (next). A release that moved nothing writes no due.** Each release recomputes what the due is
  read off (`Core::due_inputs`, about 58 Ir); the step's releases move none of it for a sample.
- **R6 (next). The keyexpr room of a Push not zeroed** (`PeerRoom::default` in
  `hand_lent_push`, a `memset` of 106 Ir a message).

The send side's excess (117 Ir a put) is the put's own decision and walk (`put_on_faces`,
`decide_put`, `left_due_ms` at the put's release), a row of its own after R4 to R6.

## 4. Expected effect

| step | Ir a received datagram (est.) | system calls a datagram | the round trip |
|---|---:|---:|---|
| before | 7,248 | 3 (`poll`, `recvfrom`, `recvfrom` `EAGAIN`) | 14.37 us p50 |
| R1 | about 4,050: the receive 140, the clock 36, the step 3,743, the ask about 130 | 1 | each hop about 3,200 Ir and two system calls less |
| R2 | about 3,950 | 1 | the ask takes no lock a putting thread waits behind |
| R3 | about 3,850 | 1 | |
| R4 to R6 | about 3,550 to 3,650, against zenoh-pico's 3,527 | 1 | |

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

The bound of R1 is reasoned, not measured: without it a quiet group-only session whose idle wait
is seconds long (the tests open members with 5,000 ms) would wait that long at a close or a stop of
its read task, where the wake ended the wait at once before R1.
