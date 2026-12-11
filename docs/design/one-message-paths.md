# The put and the receive of one small message

What one put of 8 bytes and one delivery of it cost the CPU, and the structure that makes both
cheaper than the twin they are compared with. The figures are callgrind instructions per message
of the pthread build, 144 puts a batch, one link, one subscriber; they count what a message runs,
not the socket.

| | twin | wz, pin of 12-09 | wz, main (walked in the code) |
|---|---|---|---|
| put | 1,329 | 3,005 + 232 for its static payload | about 2,300 |
| receive | 561 | 2,697 | about 2,640 |

Main's put no longer takes the session (`put_prepared`): the session's lock, its verdicts, the
decision and the key's copies, about 720, are gone. Its receive is the pin's but for the let-go's
memo of its inputs.

## The idea

Between two messages of one stream nothing changes but the payload, and wz derives everything
again for each. The twin does not: it keeps the bytes before the payload and the place they go to.
So wz keeps them too, on both sides, as an exact-match cache in front of the general path (an
inline cache, as a compiler's call site keeps the last receiver it met): a hit compares once and
does the message's own work; a miss runs the general path, unchanged, which fills the cache. One
general body stays; nothing is decided twice, because what the cache holds is what that body
decided, and what it stands on moves an epoch the hit reads.

## Put

| step | what | saves | put after |
|---|---|---|---|
| P1 | a payload no deleter releases is its value's own words: no block taken, none given back | 350 | 1,950 |
| P2 | a prepared put whose faces each hold a frame open in the caller's window is appended to it: head, payload length, payload, under the conduit's lock, before a room, a deadline or a frame is thought of | 890 | 1,060 |
| P3 | the prepared put is asked for first, before the put's way, answer and passes are laid out | 150 | 910 |
| P4 | the C door reads no option field where the options are the defaults | 100 | 810 |
| P5 | outside a window: the frame's header and the head written into the slot in one walk (`push_whole` with the head), no encoder called through a pointer | 450 of an unbatched put's 2,780 | |

P2 is safe because an open frame is the general path's own answer to every question it skips: the
link was up, the limits settled, the room there. What can move since, the send gate, a congestion
close, declarations owed to the face, a blocking sender waiting for the face's room, deferred
sends and a Control frame left open, is read (one load each). A frame that cannot take the message
whole leaves it to the general path.

## Receive

| step | what | saves | receive after |
|---|---|---|---|
| R1 | a link's reader keeps the last Push it handed on: its bytes up to the payload's length, the row it reached, and the epoch of the tables; a record that begins with those bytes under that epoch is that row's | 1,600 | 1,050 |
| R2 | a run: the row stays pinned from one record to the next while the records hit, so the session's lock, the pin and the let-go are the run's and not the message's; an undeclaration moves the epoch and waits for the pin as it does now, so it waits for one callback at most | 550 | 500 |

R1's bytes hold no timestamp (a Push that carries one is not kept), and only a Push that reached
exactly one subscriber, with no gate that judges a sample by itself, is kept.

## Size

The caches are host forms': the MCU images must not grow, which each step's reading of the three
images (`size_verdict`) says. P1 and P2 are the common code's and are weighed there; R1 and R2
are gated by the threads form.

## What is not this document's

The record's decoder (`docs/design/receive-one-reader.md`) and the get's send
(`op-cost-declare-get-open.md`). The steps of that document's put section that P2 and P5 carry
out are its 8, 21 and 22.
