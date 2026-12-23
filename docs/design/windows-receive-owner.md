# One owner of a socket's receive on Windows

Status: in progress, 2026-12-23: section 5 is built, and section 3's order is a rule with its tests
that no close goes by yet. It starts once the owner pool's places (`RL-6` in
`docs/size/steps/reloc-free.md`) are on main, since both change `erased_socket.rs` and
`stream_link.rs`.

## 1. The defect

A socket has one structure for the receive the system writes (`Slot::op`), and its rule is that one
thread at a time reaches it. Nothing enforces the rule. A closing link breaks it: `close_turn` holds
the link's send half alone and reads its peer to the end (`read_to_peer_end`), while the session's
reader may be posting a receive on the same socket. Two receives posted over one structure leave the
system writing a structure that is reused, and a count of packets that does not come out.

## 2. The owner

`ReadRight` is a value a socket is made with, neither `Clone` nor `Copy`, which the link keeps in its
receive half (`RxHalf`). Every act on the receive takes it by `&mut`: a read, an accept, the end of
what stands, a move to another port. No read is left on `&self`, so a second post beside the first
does not compile.

**The pair of right and socket.** On Windows the right holds the socket it reads (its `Posted`), and
its reads take no other socket, so there is no pair to get wrong. A POSIX read completes in the call
and shares no structure: there the right is of no bytes and its read is given the socket, so a wrong
pair could post nothing twice. The right is thus a type of the socket trait's own, one for each
host. The drop of the right ends what stands, before the socket it reads is closed.

## 3. A close that reads nothing of another's

The reader's seat already says who reads a session's links (`engine/seat.rs`), and a close already
leaves its rows to a reader it finds there (`let_go_link`, `hand_over_close`, `read_ends`). Reading a
peer to its end follows the same rule. The close tries the seat before it takes the session's lock,
since a read slot ranks before that lock, and never waits for it there.

| Who sits in the seat | Who reads the peer to its end | What the close waits for |
|---|---|---|
| nobody | the close, which sat down | the peer's end or the link's due, as today |
| another thread | that reader, as it stands up | the reader's word that it is done, or the link's due |
| the closing thread itself, in a callback (`sits_here`) | the read the callback runs in, as it ends | its own writes alone |

The close leaves the peer's end to a reader **before** it tries the seat, and a reader looks at what
was left **after** it stood up, with a fence between the two on either side, as `let_go_link` has: a
close that tried first could find the seat taken, and the reader stand up and look before anything
was left, and nobody would read the peer. A close that sits down takes it back. The rule is
`crates/wz-runtime-coop/src/peer_end.rs`, whose test walks every order of the two.

In every row the close writes what the link owes and ends the sending half itself: that is the send
half's, which it holds.

## 4. A reader that does not come back by the due

A reader inside a program's callback stands up when the callback returns, which nothing bounds. The
close does not read in its place and does not wait past the link's due:

1. At the due the close marks the link's close ended, with the cause a close gives today when its
   peer's end was not read (`LostCause::CloseExpired`), and returns.
2. The socket stays open: the reader still holds the right, and the row's link goes with the reader as
   it stands up, as it does now. The peer has read the end of the stream already.
3. The reader, standing up, reads the mark and lets the row go without reading its peer: the time a
   close gives its peer is spent. What the peer had not read may be lost, as it may today.
4. A callback that never returns keeps its socket, as it keeps its row now. Nothing is freed under it.

The mark and the reader's word are one state of the link's close, moved by a compare-exchange, so of
a due and a reader that end together one alone gives the cause.

## 5. Whether a call leaves a packet

One function (`crates/wz-runtime-posix/src/windows_packets.rs`) answers it from what the call returned, and the count of packets owed is moved there
alone.

| The call answered | A packet comes |
|---|---|
| success, the port skipping a completion in place | no |
| success, the port not skipping | yes |
| `WSA_IO_PENDING` | yes |
| any other error, `WSAEMSGSIZE` among them | no |

Microsoft's text of `WSARecvFrom` gives the last two rows: `WSA_IO_PENDING` says the operation was
"successfully initiated and that completion will be indicated at a later time", and any other code
says it "was not successfully initiated and no completion indication will occur". Its text of
`SetFileCompletionNotificationModes` gives the first: with
`FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` no entry is queued where "a request returns success immediately
without returning ERROR_PENDING". A receive of no bytes that peeks at a queued datagram was measured
on one Windows host to answer `WSA_IO_PENDING`, not `WSAEMSGSIZE`.

## 6. What goes

- `read_to_peer_end` as a read of `&self` from the close's turn.
- The reads on `&self` of the stream and datagram socket traits.
- The atomics of what stands (`Slot::standing`, `Slot::stuck_read`), which one owner reads and writes,
  where no wait reads them beside it: to be shown for each reader before it is changed.
- Two orders of the present code the owner's one body puts right: `Slot::take` marks nothing standing
  before it reads the structure's result, and `holds_input_after_a_read` forgets the socket's
  readiness before it finds a completed receive standing.

The path of a receive gains no atomic. The marks' packets are bounded already (`windows_marks.rs`).

## 7. How it is shown

- With no kernel: the table of section 5 whole; the three rows of section 3 and both orders of
  section 4 over a link whose socket is a test's; a program that uses a right twice, which must not
  compile.
- On Windows, one bounded run: two sockets, one port, a fixed small count of closes beside a read, no
  loop that waits for a race, each thread ended by a flag a panic sets too, stopping at the first
  second post.
