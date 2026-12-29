# One owner of a socket's receive on Windows

Status: built, 2026-12-23, except the bounded run of section 7 on Windows, which its owner starts.

## 1. The defect

A socket has one structure for the receive the system writes (`Slot::op`), and its rule is that one
thread at a time reaches it. Nothing enforces the rule. A closing link breaks it: `close_turn` holds
the link's send half alone and reads its peer to the end (`read_to_peer_end`), while the session's
reader may be posting a receive on the same socket. Two receives posted over one structure leave the
system writing a structure that is reused, and a count of packets that does not come out.

## 2. The owner

`ReadRight` (`crates/wz-runtime-coop/src/read_right.rs`) is a value of no bytes, neither `Clone` nor
`Copy`, made once for a socket and kept by who reads it. A read of a socket that is shared takes it:
`try_read_by` and `read_posted_by` of a stream, `try_recv_by`, `recv_waiting_by` and
`recv_posted_by` of a datagram socket, and a wait for input that ends a posted receive first
(`wait_readable_by`). A holder lends it for one read (`ReadRight::lend`) and is without it for as
long, so a second read beside the first does not compile. Who holds the socket alone needs no value:
`try_read`, `try_recv`, `recv_waiting` and a group socket's reads take the socket by `&mut`, which is
the right.

| Socket | Where its right lies |
|---|---|
| a link's stream or datagram socket | the receive's buffer (`Reading`), behind the borrow that a receive already takes |
| a UDP port shared by several links | the port's reads (`PortReads`), under the port's lock |
| the stream below a TLS session | lent to the session for the turn that may read, absent in a write or a shutdown |
| the socket below a DTLS session | the session's side, reached on its turn |
| a QUIC endpoint's socket | the endpoint's state, under its lock |

**The pair of right and socket.** The right names no socket. The one way to make it
(`ReadRight::of_one_socket`) is `unsafe` and its contract is the pair: no other right reads the
socket, and this one reads no other. Each is made where the socket is taken by value, or beside an
exclusive borrow of it. A right that held its socket would be two types, one for each host, and a
word in each link; this one costs the path of a read nothing.

A listener's `AcceptEx` is posted over the same structure and is not under the right: one thread
accepts on a listener, and no close of a link reaches it. The lines whose reads end in their call (a
socket of another family, a pair of pipes, a serial line) keep a read of `&self` too: none leaves a
receive standing.

## 3. A close that reads nothing of the socket

A close's turn (`StreamFlow::close_turn`) writes what the link owes, ends the sending half, and then
answers `Reads` with the due it gives its peer: it never reads. Reading the peer out is the
turn of whoever holds the link's read side (`StreamFlow::read_out_turn`), and with none left it is
the link's drop, which makes the same turns and holds the link alone.

One rule lets go of a peer, whatever is left to write or to deliver (`StreamFlow::done_by_us`): it
ended its stream, or it was silent for the whole lease it advertised, or the close has taken its linger,
ten seconds from where it began. What the peer sends breaks its silence, and so does what it takes, of
the link or of what this end's stack holds for it (`StreamSocket::peer_counts`); neither moves the ten
seconds, so no peer holds a close for longer.

What a close guards is the bytes its own stack still holds, which a reset throws away, and those the
peer's stack holds for a program that has not read them yet, which Windows throws away at a reset and
Linux keeps. A connection let go of is reset only by a send of the peer's, so a peer that says nothing
more loses nothing.

The lease is the one thing a peer says of its silence. How many KeepAlives it makes of one is its own
setting, which no message carries, and a peer that paces them by a tick, as zenoh-pico does, sends none
at the end of a tick it spoke in: at three in a lease it is silent for up to two thirds of it, and at
two for all of it. So the silence listened for is the whole lease, and no shorter part tells a live peer
from a gone one. A peer that hangs with every byte holds a close that long, and one of the default
lease, 10 s, for the linger; one that reads its Close ends its stream and is let go of at once.

One healthy peer reads the Close, keeps its stream and never speaks again: a zenoh-pico peer that
dialled, whose socket its session's link owns and not its record of the node it lost. On the wire it
is a peer that has not read the Close yet: that a stack acknowledged a byte says nothing of the
program above it. So it is waited for as one that is behind, for its lease of silence, which at the
default one is the linger. Every other node ends its stream as it reads the Close, a zenoh-pico client
and one that accepted the link among them, and an idle one costs the close a round trip.

A question in front of the Close would tell the two apart: zenoh-pico answers a Query none of its
queryables matches with a ResponseFinal in the order it read it
(`vendor/zenoh-pico/src/session/queryable.c` @ `_z_session_send_reply_final`), where its build has
queryables. It is one more message on the wire of each such close, and is not sent.

Three losses are left. On a Windows peer, and on any whose program reads no more once a send of its own
failed: a program that speaks again after it was silent for longer, and one still behind when the
linger is over. And on every host, what this end still holds for a peer that has not taken it by then,
whether or not it still reads.

What each stack answers, and so where the linger (`LINK_CLOSE_LINGER_US`) is left:

| Stack | What it is asked | A peer that has all and never ends | A peer that takes no more |
|---|---|---|---|
| Linux, Android | `TIOCOUTQ`, the end of the stream counted as one | let go after its lease of silence | the linger |
| macOS | `SO_NWRITE` | let go after its lease of silence | the linger |
| Windows 10 1703 and later | `SIO_TCP_INFO`, a state past FIN_WAIT_1 | let go after its lease of silence | the linger |
| an older Windows, another Unix | nothing tells | the linger | the linger |
| Zephyr's sockets | nothing tells: no option or request of theirs reads what a connection owes | the linger | the linger |
| lwIP | not asked: its shutdown ends both halves, and lwIP sends on what it holds | let go at once | let go at once |
| a Unix-domain socket | not asked: a write lies in the peer's queue as it returns | let go at once | let go at once |
| a TLS session | the stream below it | as below | as below |
| a QUIC connection, a vsock socket, the program's own transport | nothing past the delivery the link itself runs | the linger | the linger |

What a stack keeps for its program at a reset is held by
`a_reset_takes_what_a_program_had_not_read_on_windows_alone`, run on both.

The time is the session's clock, or the waits the close made where that stood still for them. A wait
of a millisecond takes about twelve on a Windows host, so a close that counted its waits alone held a
linger of 10 s for 120.

| Who sits in the reader's seat | Who reads the peers to their ends | What the close waits for |
|---|---|---|
| nobody | the close, which sat down, before it closes a row | the peers read out, or the due |
| another thread | that reader, as it stands up | the reader, or the due |
| the closing thread itself, in a callback | the read the callback runs in, as it ends | its own writes alone |

The links are read out side by side (`let_go_links`), so the whole waits for the slowest peer alone and
several that hang cost one linger. A reader of another thread that is in a callback as the close begins
may add its own: the time is told from where it reads the peers out.
The close marks the session released **before** it tries the seat, and a reader looks at the mark
**after** it stood up, with a fence between the two on either side
(`ReaderSeat::sit_after_a_mark`, `Seated`'s drop): a close that tried first could find the seat
taken, and the reader stand up and look before the mark, and nobody would read the peers.

A session of one face closes as a table of one link: its link's drop reads the peer out. In a build
with threads and neither `listen` nor `group`, a close therefore does not wait for a reader that is
in a callback; that reader reads the peer out as it stands up.

## 4. A reader that does not come back by the due

A reader inside a program's callback stands up when the callback returns, which nothing bounds. The
close does not read in its place and does not wait past the due:

1. At the due the close marks the time over (`CloseMark::expire`), tries the seat once more and
   returns.
2. The socket stays open: the reader still holds the right, and the row's link goes with the reader as
   it stands up. The peer has read the end of the stream already.
3. The reader, standing up, reads the mark and ends each link in one turn, with no wait. What its peer
   had not read may be lost, and the link's loss says so (`LostCause::CloseExpired`), with a
   warning in the library's log of the frames and the bytes that never left.
4. A callback that never returns keeps its socket, as it keeps its row. Nothing is freed under it.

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

## 6. What went

- The read of `&self` from the close's turn, and the reads on `&self` with no right of the stream and
  datagram socket traits.
- Two orders the Windows code had wrong beside a second reader: `Slot::take` marked nothing standing
  before it read the structure's result, and `holds_input_after_a_read` forgot the socket's
  readiness and then found a completed receive standing, which told nobody.

The atomics of what stands (`Slot::standing`, `Slot::stuck_read`) stay: a wait reads them beside the
reader. The path of a receive gains no atomic. The marks' packets are bounded already
(`windows_marks.rs`).

## 7. How it is shown

- With no kernel: the table of section 5 whole; a close beside a receive, and one beside a read
  posted into the link's buffer, that make no read of the socket, a reader's turn and a link's drop that read the peer out, and a reader past its due; every
  order of a close and a stand-up, in the model checker beside `engine/seat.rs`; a program that uses a
  right twice, which does not compile.
- On Windows, no test sets a close beside a reader on two threads: which of the two comes first would
  be the host's to say. The turns of both are ordered by the tests above, and a close holds no right to
  a read. In every Windows test a second reach of a socket's receive beside a first is refused before
  Winsock is called (`posted::reads_under_way`), and the read or the wait that made it fails.
