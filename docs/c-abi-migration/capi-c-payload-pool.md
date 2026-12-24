# The zenoh-c ABI's payload in the pico ABI's body

Status: design, 2026-12-25. The first payment of `debt-zenoh-c-abi-heap-after-open`; the kind is a
structural replacement, judged when it is finished.

## 1. The cell

What the zenoh-c ABI (`wz-capi-c`) takes of the heap after a session opens, read by
`crates/wz-capi-c/tests/capi_c_heap_after_open.rs`. Sending takes nothing. A payload does: its state in
a box and its bytes in a list, each a block of the process's allocator, wherever a program makes one,
clones one, reads one into a string or keeps one a session delivered.

## 2. The one body there is

The pico ABI holds a payload in the owned value's own words (`ByteBuf`, three words) over a share of a
block (`Block`), and a block comes out of one arena reserved once
(`crates/wz-capi-pico/src/bytes.rs`, `crates/wz-heap/src/tlsf.rs`). Everything the zenoh-c ABI's
payload does today, that body does already:

| the zenoh-c ABI's form | the body's |
|---|---|
| `Payload::Owned`, a list of its own | `ByteBuf::copy_of`, a block of the arena |
| `Payload::Counted` and `BytesState::share`, a second copy the first clone makes | `ByteBuf::try_clone`, one more holder of the block |
| `Payload::Lent` (`LentBytes`) | `ByteBuf::lent` |
| `Payload::External` (`ExternalBuf`), the caller's buffer and its deleter | `ByteBuf::aliased` over a `Release` |
| `Payload::Shared`, the storage a link read into | `ByteBuf::lent_in` over a receive buffer, else an alias whose release lets the storage go |
| `Payload::Issued`, a chunk of shared memory | an alias whose release lets the chunk go |
| `Bounds`, where a payload's slices end | a chain's table, one piece a slice |
| `SPARE_STATE`, a box kept by each thread | none: the value has no box |

The owned value has room for it: `z_owned_bytes_t` is 32 bytes without shared memory and 40 with it,
and `ByteBuf` is 24, its first word never null, so the gravestone stays the zeroed value.

## 3. Where the body goes

To `wz-capi-port`, the crate both ABIs name, generic over the memory its blocks come from. The memory is
a trait of two functions, a take and a give, which the pico ABI answers with its process pools as
today; the pico ABI keeps its names as aliases, so no caller of it changes. The blocks' kinds, their
count of holders, the chains, the writer and the reservations go with the body; the `z_` doors and
the pools stay where they are.

The zenoh-c ABI's memory is the same allocator (`wz_heap::tlsf`) over one block reserved once, of
`HELD_PAYLOAD_BYTES` bytes, at the first payload or the first open, whichever comes first.

A payload no free block holds is refused in the pico ABI, whose contract the limit is. The zenoh-c
preset on a host holds upstream's contract where the two differ (`c-abi-engine-and-memory.md`,
section 3), and upstream makes a payload of any size the process has memory for, so there a take the
arena cannot answer is answered by the allocator, and its block goes back to where its address lies.
A program within the limit takes nothing after its open; one past it is served as upstream serves it.

## 4. Steps

| step | what | what it deletes |
|---|---|---|
| PB-1 | the body moves to `wz-capi-port`; the pico images are unchanged | its copy in `crates/wz-capi-pico/src/bytes.rs` |
| PB-2 | the zenoh-c ABI's owned and loaned bytes are the body's words, a delivered sample, query and reply hold it | `BytesState`, `Payload`, `Bounds`, `LentBytes`, `ExternalBuf`, `SPARE_STATE` |
| PB-3 | its owned strings and slices are payloads of one piece, as the pico ABI's are | their boxes |
| PB-4 | its writer and serializer write into blocks | their lists |

The pico writer cuts its pieces as zenoh-pico does; zenoh-c's writer hands back one slice for all it
wrote and one more for each payload appended. PB-4 states that cut to the body beside pico's, and
does not write a second writer.

## 5. The targets

| family | now | after |
|---|---:|---:|
| bytes-copy, bytes-copy-1k | 1 | 0 (PB-2) |
| bytes-clone | 5 | 0 (PB-2) |
| bytes-read | 5 | 0 (PB-3) |
| bytes-writer, serialize | 5, 6 | 0 (PB-4) |
| local-put-kept, sample-ring | 3 | the payload's part gone (PB-2), the sample's place left |
| get, get-with-payload, get-err, get-channel, query-kept, local-get | 7 to 15 | the payload's part gone (PB-2) |

Each family that reaches 0 is held there by the same test. The finished replacement is held to: no
more instructions a message than the heap's form, the library's size stated before and after, and
the pico ABI's four images no larger.
