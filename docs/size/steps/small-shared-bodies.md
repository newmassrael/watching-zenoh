# Small shared bodies: what a copied line is, and the few that were copies

Status: 2026-12-20, lane inline-bodies-1220. Every ceiling is a size verdict of the api image
(`scripts/size-verdict.sh api`) of one change alone against main `0d886102a7`; the RAM of each is
+0. The instructions at a site were read from a disassembly of a host library of every feature, not
of the api image itself. Kind: a diet.

## 1. The question

The api report's lines of small helpers, summed over the bodies they are inlined in, read as if
each helper were a body copied many times. Each was read for what it leaves at a site, and measured
where a body could be taken out.

| helper | what a site holds | ceiling, api |
|---|---|---:|
| `RawLock::lock`, `RawLock::unlock` | the call of the one body and its argument | nothing to take out |
| the allocator's static | the call of the one body and its arguments | nothing to take out |
| `obj_retire` | constants and a jump to `retire_block` | nothing to take out |
| `handle_at` | a load and a test, about a call's size | not measured |
| `runtime_cell`'s loads, stores and exchanges | the atomic instruction | nothing to take out |
| `SpanCols::next` | the call of the one body and its arguments | nothing to take out |
| `session_handle` | a load and two tests | +0 |

## 2. What was copied

| body | what was copied | ceiling, api |
|---|---|---:|
| `wz_codecs::read_judged_by` | the cursor, into a second one and back, at every judged read | -928 |
| `BlockRows::get` | the bound, the place and the made mark of a face's row | -856 |
| the arena's `remove` | the unlinking of a free block | -368 |
| `FacePlaces::face` | the call of `FaceTable::get` and the held test | -272 |
| `first_interface_in` | the walk of the host's interfaces | -224 |
| `MulticastPeerId::from_wire` | the clamped copy of an identity | -160 |

Instructions are read from one run of `host-peer-admin` each, an empty call's taken off, by the
coordinating session. Measured and dropped: `has_bare_flag` out of line (+16), the drop of a callback's parts out of line
(+796), an outbound message's kind told by one constructor (+0), and `QosLevels::of_bits` out of line
(-240, and 36 instructions more in each put) and `ByteBuf::piece_bufs` asking a lent chain's mark
alone (-112, and 25 instructions more in `lend_runs` at each reply a get is handed, 111 to 136).

## 3. SB-1: three bodies

- `read_judged_by` puts the read's admission on the cursor it is lent and the cursor's own back
  after it. The read moved the lent cursor before as well, whether it failed or not, so no caller
  sees another position; the one reader that keeps its cursor for a second read
  (`read_push_owned`) reads ahead on a copy of its own.
- `first_interface_in` and `MulticastPeerId::from_wire` are out of line, neither on the path of a
  put, a get or a received sample.

## 4. Held: three bodies on a message's path

`BlockRows::get`, the arena's `remove` and `FacePlaces::face` are not in SB-1. A tip that held them
with SB-1 and `piece_bufs` answered a get in 53 instructions more than its own parent (11,636.2 to
11,689.4). Each is to be counted against the commit it was made on before it is taken.

The slot map's `find_row` is one body already and judges a generation and a state, which a face's
row has not, so `BlockRows::get` has no body to share with it.
