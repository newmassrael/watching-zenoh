# A byte field written from where a chain of chunks holds it

Status: request to the SCE session, forwarded by the coordinator. It follows the advanced cache's
move to chained chunks (since replaced by `docs/size/steps/adv-kept-sample.md`): a cached sample's payload,
encoding schema and attachment lie in a chain of fixed chunks of the session's chunk table
(`crates/wz-session-core/src/chunks.rs`), and a recovery reply writes them from there. Numbered
SR18, after `docs/sce-proposals/codec-hand-code-zero.md`.

## 1. What the pinned SCE already gives

A byte field's parts are a run of slices: `Bounded<FrameRun<'a>, MAX>`
(`out/wz-codecs/msg_put.rs` @ `MsgPutExtensionsHas0x12Parts`, `out/wz-codecs/ext_zbuf.rs` @
`pub value:`, `out/wz-codecs/encoding.rs` @ `pub schema:`), written slice by slice through
`ByteRun::write_to` (`vendor/sce/backends/rust/forge-runtime/src/bounded.rs` @
`pub trait ByteRun`). So the wire takes a gathered payload, attachment and schema as they are,
and wz uses it already for a get's parameters (`crates/wz-session-core/src/lent_request.rs` @
`FrameRun::new(pieces)`).

What it does not take is a run whose slices are not already laid out as an array:
`FrameRun` is a lent pointer and a count over `FrameBytes`
(`vendor/sce/backends/rust/forge-runtime/src/table/layout.rs` @ `pub struct FrameRun`). A
chain's slices are found by walking its links, so wz would first write one `FrameBytes` per
chunk into an array of its own: an array on the answering thread's stack whose length bounds how
many chunks a cached sample may take, a bound no upstream cache has.

## 2. Request

### SR18. A run the sender walks

A byte field's run may be one the sender walks rather than an array it lays out: the codec asks
it for its length once (the length prefix) and for its slices in order (the write), and never
asks for an array.

- One shape that serves: a `FrameRun` form over a walker, `FrameRun::walked(&'a dyn RunWalk)`,
  where `RunWalk` answers `len()` and `each(&mut dyn FnMut(&[u8]))`; the array form stays as
  it is. Another: the parts of a codec generic over `R: ByteRun` in its byte fields, written by
  the one generic writer. SCE chooses; wz asks only that no array of slices is needed and that
  the writer is not instantiated twice in a build that writes both forms (the size rule of
  `codec-hand-code-zero.md` section 1).
- The table form's place for a run (docs/adr/0180, D5) states whatever form SCE chooses.
- An encode alone reads it: a decode still yields `FrameBytes`.

Acceptance:
- forge-runtime: a walked run of several slices writes the bytes and the length an array run of
  the same slices writes, and compares equal to it (`same_bytes`); a walked run of no slice is
  empty.
- wz: `wz-codecs` `it` vectors unchanged; the advanced cache's answer of a sample across chunks
  writes the reply an unchunked sample of the same bytes writes (the chained cache's
  "answered whole" case; `docs/size/steps/adv-kept-sample.md` replaced that cache).
- Size: the codec job of `pico-api-coop-nostd` does not rise.

## 3. What wz does meanwhile

wz writes the chained cache's queue, admission, keep, eviction and withdrawal now. The switch of
the cache to chunks lands as one item after this request lands and the pin moves: no intermediate
landing regresses a reply or grows a release library.

The order was not kept: the switch reached main first, in the merge 017e13c6a2 of 2026-12-10, while
the pin still lacked this request, so a reply of a sample across chunks is refused by its writer
(`lent_response.rs` @ `fn lent_run`) until the pin carries SR18.
