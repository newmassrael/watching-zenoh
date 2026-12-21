# A link's route table on the receive path, folded

Status: reference, 2026-12-17.

A link's route table was built on two tips on 2026-12-15 and 12-16, measured and folded; none of it
is on main. This note keeps what was tried, what it read and why it stops, so it is not built again.

## 1. What was built

The receive's third stage put one table of routes in each link's read in the place of the four
Pushes it keeps (`docs/design/one-message-paths.md`, R1), of the receive key plans
(`rx-key-plans`) and of the read team's own walk of the published rows. A route held a key as its
peer names it, the bytes before its Pushes' payload, and the places of the rows the key reached,
good while the tables' count of moves stood. Eight routes a link with `std`, four without. Two
stages before it went with it: the rows of a kept Push, any count of them, and a stretch handed to
its subscriber in one call of the callback's.

## 2. What it read

Instructions a message of the read thread, callgrind, 8 B, TCP, batching on, one key, 60,000 reads of
one frame each. "Per" is the difference of the runs of 1.2 M and 200 K messages, 20 and 3.33 a frame,
so what a read costs cancels in it; "net" is the run of 1.2 M less the idle run, so it stays. Main is
read at `c37e188d8b`, in the profile `host-peer-ext-admin`; the library is the form whose size the
gate holds. Size is against main, in bytes.

| | main | first tip | second tip |
|---|---:|---:|---:|
| per, the package | 216.8 | 209.3 | 225.9 |
| net, the package | 336.5 | 358.4 | 359.0 |
| net, the library | 2,014.7 | 2,010.3 | 2,011.4 |
| size: nostd, pdef, api | 0 | not read here | +1,664, +4,400, +4,512 |

zenoh-pico reads 2,649 net in the same runs.

## 3. Why it stops

- **A message had little left to give.** Main's run already knows a Push by its bytes and hands it
  with no lock and no match. Its walk, the sample's hand and the callback's four bodies took 166 a
  message; the table's comparison, its stretch and the callback took 164.
- **A read paid for it.** A read took about 590 more on the first tip: the walk 402 to 709, the
  call's beginning 24 to 95, the route's own step 62, and 78 of the pool's read below. Twenty
  messages a frame do not repay it, and one a frame repays it least.
- **The second tip's premise was wrong.** It asked the table once a stretch in one loop, on an
  estimate that the second look cost 160 to 230 a read. The walk gave back 83 a read, and the loop,
  asked of every Push, took 5 a message more than the comparison it replaced. The net did not move.
- **What it deleted weighs nothing where size is held.** The key plans are off in all three images,
  so their deletion frees no byte there. Which symbols grew was not read; the second tip carries the
  pool's read and the rows' reach by place too.
- **The call cannot be kept across reads.** A call begun and held while the read waits on its socket
  would hold an undeclaration until the peer's next frame, so its beginning and end stay a read's.

## 4. What is left of it

- The read of a pooled backlog (a buffer read to its end while another is free, then a run of the
  pool's buffers) was built under the same tips and is kept on a branch of its own. In these runs no
  backlog forms and it costs 78 a read (the receive 246 to 302, the pool's count 29 to 51), so it is
  no gain that has been read. It lands only on a reading of a cell whose peer outruns its reader.
- The reassembly in one body was not begun. It stands on its own, with no route table under it.
- `rx-key-plans` and its deletion go back to where they were: main carries it, off by default.

The next step of the receive is in `docs/design/receive-one-reader.md`, 8.12.
