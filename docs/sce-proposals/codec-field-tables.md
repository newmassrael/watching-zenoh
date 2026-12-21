# Cold codecs as field tables

Status: reference, 2026-12-07.

A request to the SCE session that a cold codec be read and written by one walker over a static
field table instead of a printed body per field. SCE took it (its ADRs 0173, 0180 and 0203); wz
keeps every codec printed until a codec's table is the smaller
(`docs/sce-proposals/codec-hand-code-zero.md`, SR17). The figures are the size ledger's
(`scripts/lib/size_ledger_gate.py --explain`); the diagnosis this answers is
`docs/size/win-budget/codec-scale.md`.

## 1. Why a table

A printed codec reads and writes one field each, and the forge runtime's reads and writes
(`SceReader::take_array`, the extension entry walk's `next`, `SliceSink::put`,
`SceReader::read_vle_u64`, `take_slice`, `settle`) are inlined again at every field of every
codec a build links. zenoh-pico reads a ZInt by one function (`_z_zint64_decode`, 202 B) and an
extension chain by one iterator with a callback (`_z_msg_ext_decode_iter`, 165 B) for every
message.

ADRs 0136 to 0141 took the loops out of the fields (one chain routine per rule, one VLE encoder,
one ZInt reader, one fixed-list push). What is left is the field's own straight-line code, the
right shape for a hot codec and the wrong one for a cold one: a declaration, an interest, an OAM,
the handshake, the join, a close, a keep-alive, scouting and a response final are read once per
entity, session or link event, and they are most of the codec area's kinds. Two more shapes add
to it:

- **Structurally identical documents compile apart.** `decl_subscriber`, `decl_queryable` and
  `decl_token` differ in their names only, and so do the four undeclarations; zenoh-pico writes the
  three through `_z_decl_commons_encode` and reads the trivial undeclarations through
  `_z_undecl_trivial_decode`.
- **A chain's rule is a type** (ADR 0136's amendment), so each chain of each codec is an instance of
  `read_chain_into` and of the walk.

## 2. What the generator could do

1. **A cold codec is a table.** For every codec not on the build's hot path (ADR 0140's sites: the
   roots `--inline-decode-for` names and every read a hot body makes), emit a `static` field table
   in place of the straight-line `read_into` and `write_source`:
   one row per field, its kind (a header byte and the bit ranges read off it, a ZInt of a width, a
   fixed array, a length-prefixed byte string or text under its bound, an embedded codec by its
   table, a variant on a tag by the tables of its arms, a repeat, an extension chain by its table of
   known identifiers), its gate (the header bit or the field it is present under) and its place in
   the value (an offset in the `repr(C)` view, or a setter index). The runtime gains one reader and
   one writer, each one function for every table, generic over nothing, out of line:

       pub fn read_table(reader: &mut SceReader<'_>, table: &'static FieldTable, out: *mut u8);
       pub fn write_table(sink: &mut dyn SceSink<Error = CodecError>, table: &'static FieldTable,
                          src: *const u8) -> Result<(), CodecError>;

   The view and the owned forms keep their public types; only where their reads and writes are
   compiled moves, as ADR 0141 moved the list push. This is ADR 0135's shape for the codec kind: a
   document of the static class run by one walker that reads its tables. The same split is the
   table-driven parsers of the protobuf family (upb's mini-tables, the C++ table-driven parser) and
   of the embedded ones (nanopb's field descriptors, its default and only form).
2. **A hot codec stays printed.** The roots and their transitive reads keep today's bodies, held in
   place (ADR 0140). No hot read calls the table walker; a test of the generated set says so.
3. **Identical layouts are one table.** Two documents whose fields, gates and bounds are the same
   share one table; their types stay theirs. With (1) the cost of a declaration kind is its table
   row, and a set's identical kinds cost one table.
4. **A cold chain's rule is data.** A cold codec's extension chain is a table of its known
   identifiers (each: the slot it is held in, or a refusal for a mandatory one it does not know)
   read by one chain routine over the one extension entry; a hot codec's chain keeps its typed rule.

## 3. What turns red if it is wrong

- The codec vectors of every document (`<sce:test-vector>`, held on the Rust and the C11 emission)
  and wz's round-trip suites (`crates/wz-codecs/tests`), whose bytes are unchanged.
- A generator test that no body of a hot codec calls `read_table` or `write_table`.
- wz's receive window row (`docs/size/win-budget/ir-receive.md`), which a table read on the data path
  would raise.
