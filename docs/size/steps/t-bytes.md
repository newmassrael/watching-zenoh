# The byte chain: zenoh-pico's `z_bytes`, job by job

The register's steps `TB-1` to `TB-4` (`deploy/size-steps/register`), carried by the
replacement `T-BYTES`, owned by `e2e-core-c-1215`, and the step that consumes them, `ADV-B`
(`docs/size/steps/adv-doors.md` 4.2). This note is the structural replacement planned as row D3
of `docs/size/win-budget/text.md`: one byte chain shared by the doors and the session, the
writer and the serializer writing through one writer, no second buffer type on the door side.

## 0. The cell and the target

Read on 2026-12-17 from the ledger's explain reports (`size_ledger_gate.py --explain <case>`,
zenoh-pico pin `6a881c21dad1`). wz's owners `wz_capi_pico::bytes` and `wz_capi_pico::serde`
lie in the doors area; zenoh-pico's same job lies in its language area (`src/collections`) and
in its doors (`src/api/serialization.c`, the `z_bytes_*` of `src/api/api.c`).

| case | wz `bytes` | wz `serde` | wz pair | zenoh-pico, the same job |
|---|---:|---:|---:|---:|
| pico-api-coop-nostd | 5,736 | 1,805 | 7,541 | 10,143 |
| pico-client-coop-nostd | 5,252 | 1,805 | 7,057 | 9,936 |
| pico-peer-coop | 5,276 | 1,805 | 7,081 | 9,936 |

zenoh-pico's figure is `src/collections/bytes.c` 3,368, the arc-slice bodies the bytes reach
1,539 (1,393 in client and peer; `_z_arc_slice_elem_clear` is eight inlined copies, 968),
`src/api/serialization.c` 3,800 and the `z_bytes_*` doors of `src/api/api.c` 1,302 (1,241),
each body by its symbol, its inlined callees in it. D3 read the wz pair at 8,050 on its day;
it reads 7,541 today.

Outside the pair, the api image pays for wz's payload being one slice where zenoh-pico's is a
list of slices: `WalkedSample::flat` 185, `view_over` 345 and `copy_whole` 411
(`wz_ext_pubsub::advanced_subscriber::walked`), and `get::lend_whole` 156 and
`get::lend_copied` 384, which lay a part lent across several chunks whole before a C door
may read it.

**Target**, per D3: the wz pair at most **4,500 B** in each of the three cases, and the five
bodies outside it gone (0 B). Client and peer link no walked part and stay at 0 there. RAM: no
step adds a static area, a pool or a block a payload at rest holds today (section 3.5).

## 1. zenoh-pico line by line

Every function of the files, its lines at the pin, its job (section 2) and its bytes as linked
in pico-api-coop-nostd. "two bodies": the name is linked twice and both are counted.

### 1.1 `src/collections/bytes.c` (3,368 by its functions)

`_z_bytes_t` is `_z_arc_slice_svec_t _slices` (`include/zenoh-pico/collections/bytes.h`), a
vector of `_z_arc_slice_t { _z_slice_simple_rc_t slice; size_t start; size_t len; }`
(`collections/arc_slice.h`): a payload is a list of shared slices, each a window of a
refcounted buffer. The reader is `{slice_idx, in_slice_idx, byte_idx, bytes}`, the writer
`{cache, bytes}`, `cache` the last slice while it is the writer's.

| zenoh-pico function | lines | job | bytes |
|---|---|---|---:|
| `_z_bytes_check` | 28-28 | OWN | 17 |
| `_z_bytes_copy` | 30-32 | OWN | 23 |
| `_z_bytes_duplicate` | 34-38 | OWN | 56 |
| `_z_bytes_len` | 40-47 | VIEW | 48 |
| `_z_bytes_is_empty` | 49-55 | OWN | 54 |
| `_z_bytes_free` | 57-66 | OWN | 59 |
| `_z_bytes_to_buf` | 68-82 | COPY-OUT | 172 |
| `_z_bytes_from_slice` | 83-88 | OWN | 111 |
| `_z_bytes_from_buf` | 90-96 | OWN | 95 |
| `_z_bytes_to_slice` | 98-117 | COPY-OUT | 172 |
| `_z_bytes_append_slice` | 119-126 | WRITE | 144 |
| `_z_bytes_append_bytes` | 128-141 | WRITE | 132 |
| `_z_bytes_try_get_contiguous` | 143-149 | VIEW | 99 |
| `_z_bytes_move` | 151-161 | OWN | 130 |
| `_z_bytes_get_reader` | 163-170 | READ | 23 |
| `_z_bytes_reader_seek_forward` | 172-192 | READ | 131 |
| `_z_bytes_reader_seek_backward` | 194-214 | READ | 126 |
| `_z_bytes_reader_seek` | 216-243 | READ | 175 |
| `_z_bytes_reader_tell` | 245-245 | READ | 5 |
| `_z_bytes_reader_read` | 247-270 | READ | 310 |
| `_z_bytes_reader_read_slices` | 272-312 | READ | 434 |
| `_z_bytes_writer_from_bytes` | 314-319 | WRITE | 50 |
| `_z_bytes_writer_empty` | 321-326 | WRITE | 31 |
| `_z_bytes_writer_is_empty` | 328-328 | WRITE | 9 |
| `_z_bytes_writer_check` | 330-330 | WRITE | 17 |
| `_z_bytes_writer_ensure_cache` | 332-350 | WRITE | 281 |
| `_z_bytes_writer_init_cache` | 352-366 | WRITE | 157 |
| `_z_bytes_writer_write_all` | 368-384 | WRITE | 175 |
| `_z_bytes_writer_append_z_bytes` | 386-390 | WRITE | 84 |
| `_z_bytes_writer_append_slice` | 392-396 | WRITE | 151 |
| `_z_bytes_writer_finish` | 398-403 | WRITE | 60 |
| `_z_bytes_writer_clear` | 405-408 | WRITE | 34 |
| `_z_bytes_writer_move` | 410-415 | WRITE | 35 |
| `_z_bytes_reader_remaining` | 417-419 | READ | 19 |

### 1.2 The arc slice (`src/collections/arc_slice.c`, `include/zenoh-pico/collections/arc_slice.h`)

| zenoh-pico function | lines | job | bytes |
|---|---|---|---:|
| `_z_arc_slice_wrap` | 22-33 | OWN | 107 |
| `_z_arc_slice_get_subslice` | 35-44 | OWN | 72 |
| `_z_arc_slice_copy` | 46-51 | OWN | 53 |
| `_z_arc_slice_move` | 53-61 | OWN | 33 |
| `_z_arc_slice_elem_clear` (header, `_Z_ELEM_DEFINE`) | arc_slice.h | OWN | 968 (eight inlined copies) |

### 1.3 `src/api/serialization.c`

| zenoh-pico function | lines | job | bytes |
|---|---|---|---:|
| `_ze_serializer_check` | 19-19 | OWN | 5 |
| `_ze_serializer_empty` | 21-25 | OWN | 52 |
| `_ze_serializer_clear` | 27-27 | OWN | 5 |
| `_ze_serializer_move` | 28-30 | OWN | 5 |
| `ze_serializer_finish` | 40-42 | OWN | 46 |
| `ze_deserializer_from_bytes` | 44-48 | OWN | 43 |
| `__read_single_byte` | 50-56 | DESER | 45 |
| `__read_zint` | 58-60 | DESER | 18 |
| `ze_serializer_serialize_sequence_length` | 62-66 | SER | 41 (two bodies) |
| `ze_deserializer_deserialize_sequence_length` | 68-70 | DESER | 5 |
| `ze_serializer_serialize_buf` | 72-76 | SER | 50 |
| `ze_serializer_serialize_slice` | 78-80 | SER | 47 |
| `ze_deserializer_deserialize_slice` | 82-91 | DESER | 151 (two bodies) |
| `ze_serializer_serialize_substr` | 93-96 | SER | 5 |
| `ze_serializer_serialize_str` | 98-100 | SER | 40 |
| `ze_serializer_serialize_string` | 102-104 | SER | 47 |
| `ze_deserializer_deserialize_string` | 106-111 | DESER | 44 |
| `ze_serialize_buf` | 119-122 | SER | 125 |
| `ze_serialize_slice` | 124-127 | SER | 115 |
| `ze_deserialize_slice` | 129-132 | DESER | 41 |
| `ze_serialize_substr` | 134-137 | SER | 125 |
| `ze_serialize_str` | 139-142 | SER | 115 |
| `ze_serialize_string` | 144-147 | SER | 115 |
| `ze_deserialize_string` | 149-152 | DESER | 41 |
| `ze_serialize_<number>` (`_Z_IMPLEMENT_ZBYTES_ARITHMETIC`, eleven) | 154-182 | SER | 1,357 |
| `ze_deserialize_<number>` (the same macro, eleven) | 154-182 | DESER | 978 |

Each `ze_serialize_<t>` is a serializer made, written and finished in its own body (118-139
each); wz shares one (`serialize_fixed`, `one_shot`).

### 1.4 The `z_bytes_*` doors of `src/api/api.c`

| zenoh-pico function | lines | job | bytes |
|---|---|---|---:|
| `z_bytes_to_slice` | 252-255 | COPY-OUT | 36 |
| `z_bytes_to_string` | 257-269 | COPY-OUT | 119 |
| `z_bytes_from_slice` | 271-276 | OWN | 109 (two bodies) |
| `z_bytes_from_buf` | 278-283 | OWN | 52 |
| `z_bytes_from_static_buf` | 285-289 | OWN | 69 |
| `z_bytes_copy_from_buf` | 291-296 | OWN | 87 |
| `z_bytes_copy_from_slice` | 298-302 | OWN | 50 |
| `z_bytes_from_string` | 304-310 | OWN | 74 (two bodies) |
| `z_bytes_copy_from_string` | 312-317 | OWN | 50 |
| `z_bytes_from_str` | 319-324 | OWN | 79 (two bodies) |
| `z_bytes_copy_from_str` | 326-331 | OWN | 95 |
| `z_bytes_from_static_str` | 333-337 | OWN | 84 (two bodies) |
| `z_bytes_empty` | 339-339 | OWN | 20 |
| `z_bytes_len` | 341-341 | VIEW | 5 |
| `z_bytes_is_empty` | 343-343 | OWN | 5 |
| `z_bytes_get_reader` | 345-345 | READ | 14 |
| `z_bytes_reader_read` | 347-349 | READ | 5 |
| `z_bytes_reader_seek` | 351-353 | READ | 5 |
| `z_bytes_reader_tell` | 355-355 | READ | 5 |
| `z_bytes_reader_remaining` | 356-356 | READ | 5 |
| `z_bytes_get_slice_iterator` | 358-360 | VIEW | 6 |
| `z_bytes_get_contiguous_view` | 363-375 | VIEW | 86 (two bodies) |
| `z_bytes_slice_iterator_next` | 378-387 | VIEW | 115 (two bodies) |
| `z_bytes_writer_finish` | 389-391 | WRITE | 46 |
| `z_bytes_writer_empty` | 393-396 | WRITE | 51 |
| `z_bytes_writer_write_all` | 398-400 | WRITE | 5 |
| `z_bytes_writer_append` | 402-404 | WRITE | 5 |

## 2. The jobs, and wz's bodies for each

| job | zenoh-pico | wz today (api image) |
|---|---|---|
| OWN: make, move, drop a payload | a vector of shared slices, one malloc for the vector, one per buffer | `ByteBuf` three words: `start`, `extent`, `block` (one block of the payload pools, an alias record, a receive cell, or none for lent and standing bytes); `copy_of` 123, `aliased` 125, `try_clone` 65, `Block` drop 84 |
| WRITE: `write_all`, `append` | `write_all` fills the cache slice and, full, opens one twice its length; `append` moves the other's slices in and drops the cache | `ByteBuf::append` 1,151 (`reserve` and `put_after` in it): every write and every append copies into the payload's one block, a new block twice as large when it is shared or full, and an append copies the other's bytes and its segment ends |
| VIEW: length, slices, contiguous view | slice count and windows | `segments`, `segment` over the SEGMENTED end table at the top of the block; `z_bytes_slice_iterator_next` 230, `z_bytes_get_contiguous_view` 120 |
| READ: reader, seek | walks the slices | `z_bytes_reader_t {data, len, pos}` over the one slice; `z_bytes_reader_read` 127, `z_bytes_reader_seek` 70 |
| COPY-OUT: to slice, to string, kept parts | `_z_bytes_to_buf` over the slices | `store_slice` 322, `HeldRun::text`, `Block::kept_parts` 259 (a part lent walked, laid whole) |
| SER / DESER | a serializer is a writer; a deserializer a reader | `serde` 1,805: `one_shot` 114, `ze_serializer_serialize_buf` 164, `deserialize_record` 186, `deserialize_fixed`, the writer's state in a slot of its own (`placed_state`) |

The cause of wz's extra bytes is one: a payload is one slice. The writer copies to keep it one
slice, a reader of a walked part copies to make it one, and the segment ends imitate a list of
slices on top of the one slice.

## 3. The structure

### 3.1 One chain

`ByteBuf` stays the one byte type (no second one) and its three words stay the owned value's
place (`z_owned_bytes_t`, four words with the borrow tag). It is one of:

- **one piece**: today's payload, unchanged: `start`, `extent`, `block`. Every payload a
  door makes from the caller's bytes, a received one and an empty one is this, as zenoh-pico's
  is one slice (or none).
- **an owned chain**: `extent` has the `CHAIN` bit (the bit `SEGMENTED` holds today) and the
  total length; `block` is the chain's table, a block of the payload pools holding the piece
  count and up to K pieces, each `{start, len, block}`, each piece's block a share. A finished
  table is never written again, so a clone shares it (one count up), as zenoh-pico's clone
  shares its slices.
- **a lent chain**: `CHAIN` set and no block: `start` is the lender's run
  (`wz_session_core::byte_run::RunRef`, the walked run of a part across several chunks), valid
  for the lender's call alone, as a lent one-piece payload is.

A piece's block is a `Block`: a pool block, an alias record or a receive cell share. A lent
piece is the one other kind: no block, its bytes the lender's, its life the lender's call. What
is kept past the call is copied (`z_bytes_clone`, `z_bytes_to_slice`), as a lent payload's is
today.

### 3.2 One reader of pieces

`piece(i)` and `pieces()` read all three forms; every reader reads through them:
`z_bytes_slice_iterator_next` is `piece(i)`, `z_bytes_get_contiguous_view` refuses
`pieces() > 1`, `z_bytes_len` is the total, `z_bytes_reader_t` borrows the payload as
zenoh-pico's does, `{bytes, len, pos}` (32 B, as today), and every copy out (`to_slice`,
`to_string`, a lent payload's clone, a kept part) is one body, `copy_to`,
over the pieces. `as_slice()` is answered only for one piece; each of its non-test callers is
read in TB-2a and given the piece walk or the one-piece refusal its door states.

### 3.3 One writer

`ChainWriter` is the writer's and the serializer's state: the chain and the room its last piece
still promises. `write_all` fills the last piece while it is the writer's and has room, and
otherwise opens a piece cut where zenoh-pico cuts (`_z_bytes_writer_ensure_cache`): the first
write after an empty writer or an append is a piece of exactly its bytes, the next a piece of room
twice the last's length; the block under it may be larger, the cut is the promise
(`z_bytes_get_contiguous_view` after two writes is refused, as zenoh-pico's is). No cut is longer
than the largest block of the payload pools holds (`LARGEST_BLOCK`), where zenoh-pico's heap
holds any. `append` moves the other payload's pieces in and closes the last piece, as
`_z_bytes_writer_append_z_bytes` does. No byte written is copied again but by the room-making of
3.4: `reserve`'s growth copy goes. The state fits the writer's handle (`z_owned_bytes_writer_t`,
five words), so the writer's slot kind goes with it (TB-3b).

### 3.4 K

K is a limit of the build (`PAYLOAD_CHAIN_PIECES`, in `deploy/Kconfig.limits` beside the
payload block sizes). An append that needs piece K+1 is refused with
`_Z_ERR_SYSTEM_OUT_OF_MEMORY`, zenoh-pico's code when its slice vector cannot grow, the payload
as it was. A write never is for want of a piece (coordinator ruling, 2026-12-18: what is written
is what zenoh-pico holds, the count of pieces is not): where it would open piece K+1 the writer
first makes its pieces fuller, one block at a time, each copy at most one block of the largest
room: its last piece grown to twice its cut or that room, else the first piece short of that room
filled to it with the bytes after it, the piece taken in part keeping the rest where it lies.
Each piece so filled stays full, so the copies are bounded by what is written, and a writer
holds K blocks of the largest room (K x 4,352 B by default) however its writes were cut. Past
that, or where the pools have no block, a write is refused with the same code, the writer as it
was. Its default, 16, is set in TB-2a from the C tests' longest chain, ten.

### 3.5 RAM contract (nostd, no heap)

- No new static area and no new pool: the table is a block of the existing payload pools.
- A payload of one piece holds what it holds today. A chain holds its table and its pieces'
  blocks; today the same bytes are one block, and every growth held the old block and one twice
  its size at once, which goes.
- A lent chain holds nothing: the lender's run, for the lender's call.
- K fixed by the limit; nothing grows past it.

## 4. The promise layer

A C program written for zenoh-pico reads the same answers and codes from wz. A null argument
zenoh-pico does not check is `Z_ERR_NULL` in wz (defined where zenoh-pico's is undefined), and
is no difference. Codes: `_Z_ERR_INVALID` = `Z_EINVAL` -75, `_Z_ERR_DID_NOT_READ` -76,
`Z_EDESERIALIZE` -72, `_Z_ERR_MESSAGE_DESERIALIZATION_FAILED` -119,
`_Z_ERR_SYSTEM_OUT_OF_MEMORY` -78, `_Z_ERR_GENERIC` -128.

| door | zenoh-pico | wz today | after |
|---|---|---|---|
| `z_bytes_clone` | shares the slices | shares the block; a lent one copied | owned chain: the table shared; lent: copied |
| `z_bytes_get_contiguous_view` | -75 for more than one slice; empty view, OK, for none | -75 for more than one segment | -75 for more than one piece |
| `z_bytes_get_slice_iterator`, `z_bytes_slice_iterator_next` | one view a slice | one a segment | one a piece |
| `z_bytes_get_reader` | at 0 | at 0 | at 0 |
| `z_bytes_len`, `z_bytes_is_empty` | total | total | total |
| `z_bytes_take_from_loaned` | moves | moves | moves |
| `z_bytes_to_slice` | a copy; -78 without room | a copy; -78 | a copy over the pieces |
| `z_bytes_to_string` | OK and an empty string for 0 bytes | the same | the same |
| `z_sample_payload`, `z_sample_attachment`, `z_query_payload`, `z_query_attachment`, `z_reply_err_payload` | the received slices (one) | one slice; a walked part laid whole first | one piece; a walked part as policy `held-payload-pieces` says |
| `ze_deserializer_from_bytes` | a reader at 0 | a reader at 0 | a reader at 0 |
| `ze_deserialize_slice`, `ze_deserialize_string`, `ze_deserializer_deserialize_slice`, `_string` | -119 for a cut length, -78 without room for its length, -76 for a short body, the reader past what it read | **-128 for both, the reader where it was** | zenoh-pico's (TB-1) |
| `ze_deserializer_deserialize_sequence_length` | -119 for a cut or a too-large length | **-128** | -119 (TB-1) |
| `ze_deserialize_<number>` | -76 short, -72 longer than the type | **-128 for any other length** | zenoh-pico's (TB-1) |
| `ze_deserialize_bool` | -76 short, -72 longer, -72 for a value above 1 | **-75 for another length; any non-zero is true** | zenoh-pico's (TB-1) |
| `z_bytes_reader_seek` | -76 out of range, the reader left where its walk stopped (at the end, at the start, at 0 for a negative `SEEK_SET`); -128 for an unknown origin | **-128 out of range, the reader where it was; -75 for an unknown origin** | zenoh-pico's (TB-1) |
| `z_bytes_reader_read` | the count read | the count read | over the pieces |
| `zext_interface_bytes_view` | (wz's own door) | the one slice | -75 for more than one piece, as the contiguous view |

**Named policy `held-payload-pieces`** (`deploy/Kconfig.policies`): a part the session lends
from several chunks of its own store (the advanced subscriber's held samples, a reply its own
cache answers) is `whole` (default, zenoh-pico's answer: one piece, laid by `copy_to` into a
block held for the call, so the contiguous view answers as zenoh-pico's, whose held sample keeps
its one received slice) or `fragments` (the lent chain where it lies, no copy, the contiguous
view refused for it). Every other difference above goes, zenoh-pico's answer taken.

## 5. The steps

The bodies each deletes are named by the ledger's names; the estimates are bytes removed from
the pair in pico-api-coop-nostd, before measurement.

### 5.1 TB-1: the promise of the readers

The rows marked in section 4: the deserializers' and the seek's codes and positions become
zenoh-pico's. New result kinds for -76, -72 and -119 (`crates/wz-capi-pico/src/result.rs`).
`length_prefixed`'s all-or-nothing advance goes. Tests: each refused case of each row, its
code and the reader's position after it.

### 5.2 TB-2a: the owned chain and its readers

The one-piece and owned-chain forms (3.1), `piece`/`pieces`/`copy_to` (3.2), `append`
moving pieces, the table and K. The table is a block the payload pools tag `TABLE`, whose last
holder lets its pieces go. A write after an append opens a piece of its own, as zenoh-pico's
writer opens a slice once an append dropped its cache (`OPEN` in the table's count word); a
write on a payload of one piece still grows it, which TB-3 cuts as zenoh-pico does. The reader
is `{bytes, len, pos}` and reads by `copy_to` from its position, which walks the at most K
pieces: no piece cache, the walk being shorter than the code of one. **Deletes**: the SEGMENTED
end table and its readers (`ByteBuf::segments`, `ByteBuf::segment`, `ByteBuf::append_segments`,
`ByteBuf::end_table`, `ByteBuf::is_contiguous`, `Block::words`, `Block::top`, the ends half of
`ByteBuf::append`). A chain handed to a send is joined into one block in one body,
`MovedBytes::joined_for_send` (the session's put takes one slice): an intermediate state, which
step TB-PUT deletes (section 6). Tests: each reader and the writer over one piece and a chain;
K+1 refused, the writer as it was; a shared table left to its other holder.

### 5.2b TB-2b: the lent chain and the policy

The lent chain (3.1), `ByteBuf::lent_run`: `CHAIN` with no block, `start` the lender's run; a
standing payload's bit moves to the one under `CHAIN`, so the two never read alike. Every reader
walks the pieces through one body, `ByteBuf::walk`: a table's, the lender's slices, or the one
piece. A clone, an append and a kept part copy a lent chain whole by `copy_to`, and every value
kept past its callback (a kept sample, a kept query, a reply's walked parts) lays its parts into
one block through one body, `Block::laid`, over payloads. `held-payload-pieces` (section 4) is a
build-bound policy of the runtime: `whole` lays a reply's walked payload into that block,
`fragments` lends it as the lent chain, the marshal's payload view pointing at it
(`SampleMarshal::view_payload`); an attachment and a schema lent walked are laid under both, as
an encoding is read in one slice and an attachment is the sample's metadata. **Deletes**:
`Block::kept_parts`, `get::lend_whole`, `get::lend_copied`, `get::whole_parts`. Tests: each
reader over a lent chain; both policy values over a walked reply, its kept copy among them.

### 5.3 TB-3a: one writer

`ChainWriter` (3.3, 3.4): `write_all` at zenoh-pico's cuts and the room-making past K, the
append that closes the last piece, the serializer through it, in the slot it had. The one-shot
serializations write their length and run into one piece of their own, with no writer.
**Deletes**: `ByteBuf::reserve`, `ByteBuf::put_after`, `ByteBuf::write_all`,
`ByteBuf::append`, the table's open-piece bit, `serde::one_shot`'s own writer. Tests: the
pieces and bytes after each write and append against zenoh-pico's cuts; the same length held
whatever the first write; one byte past it refused, the writer as it was; a gather that copies
one block; a refused write that leaves the writer as it was.

### 5.3b TB-3b: the writer in its handle

The state in the writer's handle, its five words, as the owned payload lies in its value's: the
pool of writers (`Kind::Writer`) and its count `HELD_WRITERS` go, the kind's number a gap and
the counts struct's `writers` kept and of no effect, as the payload's and the declared key's
were. **Deletes**: `serde::placed_state`, `serde::free_writer`, `object_slot::take_out`, the pool
of writers and its limit.

### 5.4 TB-4: slices and strings as one piece

zenoh-pico's owned slice is its `_z_slice_t` in the value's own four words
(`collections/slice.h`: `len`, `start`, and the deleter and its context
`z_slice_from_buf` keeps), its loan the value's own address (`api/olv_macros.h`,
`&obj->_val`), its take from a loan a move of the words that copies an aliased one first
(`_z_slice_move`), and a string is one slice. wz kept a slice and a string behind a handle to a
box (`HeldRun`: the block, the bytes written, a cached view), so every one made a box beside its
block and its loan read through the handle.

An owned slice and an owned string are now a one-piece `ByteBuf` in their own words: its start
and size are the loaned view's two words, so the loan is the value's address, as zenoh-pico's;
its block is the third word, the fourth null. What a slice keeps is one piece over a block of its
own from its start (`ByteBuf::kept`: a lent payload, a part of a block and a chain are copied
first), so its size word is the view's length with no flag bit. A string's block holds a
terminator after the bytes, which the size does not count (`ByteBuf::text_of`); an empty
string holds no block and starts at a terminator of the library's. A caller's deleter stays in
an alias block (`Block::alias`), as a payload's, since a payload made of the slice takes its
block over. A loaned view may be a sixteen-byte view of a hello or a string array, so a take from
a loan still copies and empties the view; when the view is an owned value's own, the value keeps
its block and lets it go with its drop, which reads the block word whatever the view says (the
family's facts are `bytes release_run`: live while any word is set). `z_bytes_from_slice` and
`z_bytes_from_string` move the words into the payload. **Deletes**: `HeldRun` with
`HeldRun::of_buf`, `HeldRun::joined`, `HeldRun::text`, `HeldRun::store_shared`,
`payload_over`, the boxing `store_run`, `free_run`. Tests: the loan at the value's address, a
take that moves the words, a payload that takes the block with no other holder, an emptied view
whose drop lets the block go, a string's terminator past its size.

### 5.5 ADV-B, the consumer

`hand_adv_sample` hands a sample lent whole as its view, and a held or recovered one by the
reply's body, now one for both (`bytes::lend_runs`, which `get::lend_parts` calls): each part
lent where it lies in one slice; a payload across several chunks lent as the chain of its pieces
(`fragments`) or laid whole by `copy_to` (`whole`); the key, the attachment and the schema laid
whole where they lie across chunks, as a C sample reads each in one slice. The marshal views the
chain (`pubsub::hand_sample_over`). `WalkedSample::view_over` stays, made public: the one body
that reads a sample over its parts, which the C marshal now reads over the lent parts.
**Deletes** from the C library: `WalkedSample::flat`, `WalkedSample::copy_whole`, `lend_area`'s
advanced use and `get::read_part`; `flat` and `copy_whole` stay in `wz-ext-pubsub` for
`Delivery::with_view`, whose readers (the Rust API, the zenoh-c library) read a sample in one
slice a part and are not in the pico images. Tests: the parts laid and lent under both policy
values; a marshal over a chain and over one piece. After TB-2b, the step whose lent chain it
lends.

## 6. TB-PUT: the put of pieces

Moved into this replacement on 2026-12-18 (coordinator: its owner `perf-tx` holds two reds).
Read on 2026-12-18 at this tree; the bytes of each body are still to read (section 6.4).

### 6.1 zenoh-pico, line by line

zenoh-pico sends a payload as the list of slices it is: nothing joins it on the way.

| zenoh-pico function | file @ lines | what its lines do with the payload |
|---|---|---|
| `z_put` | `src/api/api.c` 1363-1395 | takes the moved `_z_bytes_t` by pointer (`_z_bytes_from_moved`), hands it to `_z_write`, drops it after |
| `_z_write` | `src/net/primitives.c` 170-205 | builds one `_z_network_message_t` over the payload by reference (`_z_n_msg_make_push_put`), sends it (`_z_send_n_msg`), then hands the same `_z_bytes_t` to the session's own subscribers (`_z_session_deliver_push_locally`) |
| `_z_push_body_encode` | `src/protocol/codec/message.c` 262-, payload at 305 | writes the attachment and the payload each by `_z_bytes_encode` |
| `_z_bytes_encode` | `src/protocol/codec.c` 285-288 | the total length (`_z_zsize_encode` of `_z_bytes_len`), then the slices |
| `_z_bytes_encode_val` | `src/protocol/codec.c` 276-283 | each slice in turn by `_z_buf_encode` |
| `_z_buf_encode` | `src/protocol/codec.c` 236-244 | one slice into the write buffer (`_z_wbuf_write_bytes`, `src/protocol/iobuf.c` 320-), wrapped instead of copied where the buffer expands |

### 6.2 wz, the same path

wz's session takes one slice, so the door joins a chain first.

| wz body | file @ lines | what it does with the payload |
|---|---|---|
| `pubsub::write_family` | `crates/wz-capi-pico/src/pubsub.rs` 5252- | reads the moved payload, joins it (`joined_for_send`), hands `&[u8]` to the source's send |
| `MovedBytes::joined_for_send` | same, 3236-3255 | one piece as it is; a chain joined into a block of its own (`Flat::of`, `Flat::copy_of`, `crates/wz-capi-pico/src/bytes.rs` 1592-1605), refused without room |
| `send_on_session`, `send_on_publisher`, `advanced_block::send_on_advanced` | `pubsub.rs` 5346-, 5456-; `advanced_block.rs` 970- | pass `&[u8]` on (`config_e2e::put_protected` frames it first where a judge protects the key) |
| `Session::publish_on_wire_all` and the put record | `crates/wz-capi-coop/src/engine/push/put.rs` 5147-, `PutOn::payload` 34, `Publication` 186 | the slice by reference through the decision and every leg |
| a leg's write | `put.rs` 595 → `write_push_form` (`crates/wz-session-core/src/session_actions.rs` 3013-) → `lent_push::write_plain_put` 246- / `write_publication` | the length, then the one slice, into the slot the link lends |
| the allocating build | `put.rs` 705-717 → `push_build::build_push_*_with_meta` | the slice inside an owned message |
| the session's own subscribers | `put.rs` 1508 → `publish_to_subscribers` | a `SampleRef` whose payload is the slice |
| the router's own put | `put.rs` 1485 → `route_own_put` | the slice again |
| a publish handed to a later turn | `put.rs` 5015-5021 → `handed::keep_within` | a copy of the slice in the session's hand-off place |

### 6.3 The structure

The put's value is the session's lender run, `wz_session_core::byte_run::RunRef`, which already
reads one slice or a run walked across chunks by `len`, `each`, `flat` and `copy_into`, given
a third form: its first slice and then what a walker hands (`Rest::walked` over the SCE codec's
`RunWalk`, the trait a frame's run is written from), so a chain is handed where it lies and its
table stays `wz-capi-pico`'s own, read by its own walker, with no layout shared across the crates. Every writer of the value writes its length and then `each` piece, as
`_z_bytes_encode_val` does; the hand-off's keep copies by `copy_into`, as it copies the slice
now. **Deletes**: `MovedBytes::joined_for_send`, `SentBytes` on the send path and the send's
use of `Flat::copy_of`.

The session's own subscribers are handed the run as the links are (coordinator, 2026-12-18):
`SampleRef` carries it and the C marshal lends it as a chain (`ByteBuf::lent_run`), as
zenoh-pico hands its local subscribers the list, so no body joins a put's pieces anywhere. A join
needs a buffer the payload's size; the run's word is a value of the stack.

Steps, each landing as it is ready, each correct alone: a run past its first slice is let in at
the put's entry only once every reader of the put's payload reads a run, so no step has a reader
that could be handed one it reads as its first slice.

- **TB-PUT-a1**: `RunRef`'s walked form, its rest held in a slot the build's constants size.
- **TB-PUT-a2**: every writer of a Put in `wz-session-core` writes from a run (`PushParts`,
  `write_plain_put`, `write_publication`, `PutHead`, the one-step and at-rest sends), and a
  reply's and a put's runs become the codec's fields through one body (`byte_run::frame_run`);
  the coop engine hands `RunRef::of` its slice.
- **TB-PUT-a3**: `SampleRef`'s payload is a `RunRef`; its readers read the run, and the C
  marshal lends one past its first slice as a chain.
- **TB-PUT-a4**: the coop engine's put record, its own leg, the router's leg of its own put
  (`wz-router-core`) and the hand-off's keep (`copy_into`) take the run; the entry takes a run.
- **TB-PUT-b**: `write_family` hands a chain as its walker; `joined_for_send` goes.

### 6.4 The run's words, and what is still open

- **One code shape, its size a constant.** `RunRef` is `{first, rest: [Option<&Rest>; N]}`, `N`
  one where a run can lie past its first slice (`advanced-cache`, or `PAYLOAD_CHAIN_PIECES`
  above one) and zero where it cannot: there the array is of no byte and the run is the words of
  its slice, every test of the rest folds to none, and `RunRef::along` refuses a rest that holds
  a byte rather than drop it (a payload of one piece never hands one). No `cfg` makes two code
  shapes; the cache's chain is a variant of `Rest` under its feature, as before. The walker is
  held behind `Rest` (one word in the run), not as a `&dyn` in it (two). Held by
  `byte_run::tests::a_run_holds_its_rest_in_one_word_or_in_none`, run at 16 pieces and at one.
- **The stack.** A build of more than one piece and no cache holds one word more in each run: a
  `SampleRef` (a3) and a put's record (a4) one, a get's `ReplyRef` three (payload, schema,
  attachment), 4 bytes a word on the MCU targets; a cache's build holds none more. Against it the
  join's block, a pool block of the payload's size, goes (b). `stack_bound_gate.py` reads the bounds, the get's
  among them, at each step's merge.
- The bytes of every body in 6.1 and 6.2, per case: `scripts/size-explain.sh` over them, which
  the coordinator runs in its measuring tree; the targets per case are set when they come.
- `config_e2e::put_protected` frames the payload; a chain under it joins, or the frame writes the
  pieces.

`byte_run` (`wz_session_core::byte_run`, sessions area) stays the lender's run the lent chain
reads, and becomes the put's.

## 7. Measured

Each step's measured deltas are written in its register row as it lands; the replacement is
judged when TB-4, TB-PUT and ADV-B have landed: the pair at most 4,500 in each case, the five bodies of
section 0 gone, no old path beside the new one, no RAM added.
