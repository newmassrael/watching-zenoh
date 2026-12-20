# The shipped C library with no pointer in its constants

Status: design, 2026-12-19, replacement **RL** of the register (`deploy/size-steps/register/RL.toml`)
and its steps `RL-1` ... `RL-8`, on `13619cd1a8`. Image: the shared C library (the pico C ABI over
the cooperative engine), read by section; the static images carry the same tables as `.rodata`
with no relocation, so a step moves them by the bytes its table loses and no more.

## 1. What is measured

At core `946d475d81` the common-row shared library holds `.data.rel.ro` 14,080 B and `.rela.dyn`
21,456 B: 821 `R_X86_64_RELATIVE` and 73 `GLOB_DAT` entries of 24 B. zenoh-pico's library keeps
about 150 B and 50 entries of its own: its constant tables are C aggregates of integers and
character arrays, laid in `.rodata`, and a call through a platform's link goes through the
function pointers of the link value, filled when the link is made, not through a table. Writable
static data: wz `.data` 17,208 B against 1,528 B, `.bss` 920 B against 1 B; the TLS library's
share is equal on both sides once both are built with one configuration, and is not this lane's.

Every word of `.data.rel.ro` that holds an address costs 8 B there and a 24 B relocation, written
at load into a page that is then private to the process. A code address taken inside a body costs
neither: `lea` of the function, relative to the instruction, is resolved when the library is
linked. So the replacement moves every address a table holds into the code that reads it, or
removes the address: a value where the table held a pointer to a value, an offset where it held a
pointer into a string, a match where it held a function.

## 2. The items

Bytes of `.data.rel.ro` and relocations each holds at `946d475d81` (coordinator's reading),
what replaces it, and what is left. "rela" is 24 B a relocation.

| item | relro B | relocs | replaced by | relro after | step |
|---|---:|---:|---|---:|---|
| `TableCall` vtables (43, one per closure `AppTransport::with` is given) | 1,376 | 43 | deleted by PC-5 (`docs/design/pass-cost.md`): the table is held under the platform lock itself, with no call lent to a lock | 0 | PC-5 |
| dyn closure vtables (`FnOnce`/`FnMut`/`Fn`, 20) | ~900 | ~60 | a call by its code address (3.2) | 0 | RL-2 |
| `WireWrite` vtables (14) | 448 | 14 | a call by its code address (3.2) | 0 | RL-2b |
| other one-method trait vtables (`PieceOut`, `InTurnSink`, `OtherSets`, `MemberReplies`, `FaceRows`, `DrawsEntropy`, ...) | ~800 | ~25 | a call by its code address (3.2) | 0 | RL-2 |
| many-method trait vtables (`PlaceIo`/`PushIo`, `SendTo`, `FaceSets`, `SceSink`, `FormOut`, `ReplyOut`, `LinkReadiness`, ...) | ~3,100 | ~200 | the one implementor named (generic) where a build has one, a match of the few where it has several (3.6) | 0 | RL-8 |
| `wz_capi_pico::encoding::VIEWS` (53 views of 40 B, each its own handle) | 2,120 | 53 | the constant's mark in its handle word (3.1) | 0 (+456 `.rodata`) | RL-1 |
| `erased_socket` tables (`AppStream`, `AppDatagram`, `TlsStream`, `PosixTcp`, `UdpLinkSocket`, 240 B each) | 1,200 | ~150 | a match of the place's types (3.3) | 0 | RL-3 |
| `locator_grammar` option table | 800 | ~100 | one text of the names and their offsets (3.4) | 0 | RL-4a |
| codec chain sites (`ChainSite`, a codec's and a field's name, 33 x 32 B, generated) | 1,056 | 66 | asked of the code generator: the site as an index (3.7) | 0 | RL-7 |
| `switch.table` of `SnapshotField::names` (a `match` that answers a `&str`) | 656 | 82 | kept: one text of them measured larger (3.4) | 656 | RL-4b, withdrawn |
| scout port's call table | 96 | 7 | the port's calls by name (3.3) | 0 | RL-3 |
| pico entity descriptors (`*_FACTS`, entity statics, `*_DEFAULTS`) | ~400 | ~40 | an index into one table of plain values; the order function a match (3.5) | 0 | RL-5 |
| codec `*_EXTENSIONS_ADMIT` (10 x 64 B, generated) | 640 | 20 | asked of the code generator (3.7) | 0 | RL-7 |
| small fn-pointer structs, slice tables | 400 | ~30 | read with the step that owns each | 0 | RL-2, RL-5 |
| panic `Location`s | 72 | 3 | kept: the compiler's | 72 | - |

Writable statics: out of RL's scope. They hold no relocation, and the static RAM of the library
is a cell it wins against the reference already; moving either to the heap would trade that for
heap at open, which the owner's ruling sets at zero.

| item | RAM B | replaced by | after | step |
|---|---:|---|---:|---|
| `wz_capi_coop::engine::owners::PROCESS` (`OwnerPool`) | 1,552 | kept: out of RL's scope, static RAM is a winning cell | 1,552 | - |
| `wz_node_time::instruments::PROCESS` | 200 | kept: out of RL's scope; its contract is the one owner every ABI of the process opens | 200 | - |

## 3. The structures

### 3.1 A well-known encoding is its id (RL-1)

A loaned encoding is a handle and four words the C side never reads. Today each well-known
constant is a view of 40 B whose handle points at the state in its own four words, so the table of
53 views holds 53 addresses of itself. The handle word becomes one of three things: null (no
encoding), a constant's mark (its wire word, whose schema bit is clear, with bit 0 set: no state
of an encoding is at an odd address), or the address of an encoding's state (a pooled encoding, a
sample's, a reply's). The constants' loaned views are one table of their marks, each view's four
unread words the marks after it, the table padded by four words, so the table holds no address and
is laid in `.rodata`. An owned encoding of a constant holds the mark too, so nothing points at the
table at run time either.

Deleted: `ConstantView`, `ConstantView::of`, `ConstantView::loaned`, `VIEWS`, `is_constant`'s
address range, `OwnedEncoding::Constant`'s reference (it holds the wire word). One reader,
`encoding_view`, and one classifier of a handle word answer every door; no door reads a handle by
another path.

### 3.2 A call by its code address (RL-2)

A `&dyn Trait` of one method and a `&mut dyn FnMut(..)` are a data pointer and a vtable of the
drop, size, alignment and the method (and, for a closure, `call_once` beside `call_mut`), 32 to
48 B and 1 to 3 relocations each, made once per closure type. The engine never drops, sizes or
aligns through them: each is a borrowed callee. wz already has the one form of a borrowed callee
with no vtable, `thin_fn_mut!` and `thin_fn!` (`crates/wz-session-core/src/thin_call.rs`): a
named type per signature holding the callee's address and the one function that calls it, whose
address is taken in the code. It is as large as the `&dyn` it replaces (two words), the call is the
same one indirect call, and no table is made. The step moves every `&dyn` of one method and every
borrowed `dyn FnMut` / `dyn Fn` of the library's crates to a type that macro declares, so no
second form of a borrowed callee is left, and adds no other type of the kind.

RL-2a moves the engine's closures that the library's symbols show behind a vtable and that no
other lane's files hold: the face table's walks (`FaceSets::each`, `each_retracting`,
`OtherSets::any`), a group's answer sink (`GroupPush::answer`) and a put's leg
(`Session::walk_lent_legs`). Left for the steps that own their seams: the datagram socket's
`lend_recv` (RL-3, with the socket tables), the owners' pool's `reach` and `made` (with the pool's own calls), the
codec runtime's `RunWalk::each` (RL-7, asked of the code generator), the criterion of a
declaration's own half (`&dyn Fn(&Criterion)`, one table across many signatures), and a thread's
body, which `std::thread` boxes itself.

Not this step's: the 43 `TableCall` tables, which PC-5 deletes with the lock they are lent to; a
callee in a file PC-5 changes (`app_transport.rs`, `app_link_table.rs`, the engines'
`app_link.rs`, `program_port.rs`) waits for PC-5 to land.

RL-2b: the writer a send hands its dispatch (`tx_buf::WireWrite`) is a `thin_fn!` type, not a
trait object. A message type that writes itself (`InterestOf`, `ResponseFinalOf`,
`WrittenDeclaration`) keeps its `write_wire` as its own method and is lent as the closure that calls
it. The thin macros place their call on the line that names them (`collapse_debuginfo`), so the
stack bound's rule for a writer's call names `tx_buf/encode.rs` as before.

RL-2c: a run hands its slices to a closure of its caller's type (`Run::each`), and the walk of
its rest past the first slice takes it as a thin callback (`OnSlice`), so no reader of a run makes
a table. The codec runtime's walker (`RunWalk::each`, a `&mut dyn FnMut`) is handed one closure that
calls the thin callback, until RL-7 moves that signature.

### 3.3 The socket a place holds, matched (RL-3)

`erased_socket`'s table is made only where a place holds two or more types of one flow
(`docs/size/steps/fixed-socket-calls.md`); the common row holds a plain and a secure stream, and a
datagram and a sealed datagram. There the holder keeps the type's rank in the place (one byte,
which it has room for beside the place) and each call is a match over the place's `OneOf` nesting,
each arm the type's own method, which the compiler calls directly. The table, `SocketOps` and its
forwarders, and the `dropper` of a type go; `OneSocket` keeps the identity. A type the place
does not name cannot be held, as today. The scout port's call table is the same shape, one
implementor per build: it is called by its type.

RL-3a, first: the lend of a queued datagram (`DatagramSocket::lend_recv`, the table's `lend_recv`
and every reader) takes `LendDatagram`, a `thin_fn_mut!` type, instead of a `&mut dyn FnMut`, so
no reader's closure lays a vtable. The tables themselves follow in RL-3b.

### 3.4 Names as one text and offsets (RL-4)

A table of `&str` holds an address and a length per name. The names of a table become one array
of bytes and a table of `u16` ends, laid out when the build is compiled: the name `i` is
`TEXT[END[i-1]..END[i]]`. The one type of it is `wz_session_core::name_text::NameText`, laid out
of the table's names by its `const` constructor, so the names are still written once, where they
are today. A `match` that answers names at run time is written as an index into such a table, so
the compiler makes no `switch.table` of addresses; a `match` read only while the build is compiled
(to lay a `NameText` out) stays as it is.

RL-4a is the link keys of `locator_grammar`: the table a span is walked against holds the keys
alone (a byte each), their names are a `NameText` at the same places, and each key's reader is a
call in a `match` (`LinkKey::read_into`), not an address in the row. Deleted: `KeyRow`, its
`RowReader`, `LinkKey::reader`. The `[&str]` arrays and the other `match`es that answer a name
at run time follow as RL-4b, read off the library's symbols.

RL-4b, withdrawn by measure: the generated `SnapshotField::names` (the `switch.table` of 82
addresses `policy_document::write_layer` reads) answered from one `NameText` of each policy's
`NAMES`. Each policy's `NAMES` stays, read by its own binding, so the text was a copy of them (ship
`.rodata` +3,400 B), and each reader of a name grew: ship +480 B. The table stays.

### 3.5 Entity descriptors by index (RL-5)

The pico doors' descriptors (`SUBSCRIBER`, `QUERYABLE`, `TOKEN`, the listeners, their `*_FACTS` and
the option defaults) hold the address of a facts record and of an order function. The facts become
one table of plain values indexed by the entity's kind, the order function a match on that kind,
and the defaults' text an offset into one text (3.4).

### 3.6 Many-method traits (RL-8)

Read per trait before its step: a trait with one implementor in a build becomes that implementor,
named by a type parameter the composer already holds (the engine's `Session<..>` names every type
of its build); one with two or three becomes a match of an enum of them (`OneOf` is the place's
already). Each sub-step names the trait, its implementors per build, and the text its
monomorphised bodies add against the table's bytes it removes; a sub-step whose text grows past
what it removes is not taken.

### 3.7 Generated tables (RL-7)

`ChainAdmit` holds a slice of the identities a chain knows and a reference to its rules; the code
generator writes it. The ask to the generator's owner: lay both inline in the admission (the
identities are at most a few, the rules one per chain), so the generated static holds no address.
A chain's site (`ChainSite`) is two names, a codec's and a field's, each a `&str`, laid once per
chain and read by the chain hook by its codec's name; the ask: the site as an index the generator
numbers, with the names in one text beside it, so the hook matches the index. No wz body changes
for it here.

### 3.8 Process-wide state (RL-6, withdrawn)

Out of RL's scope: `.bss` holds no relocation, the library's static RAM wins against the
reference, and a pool made at a first reach would be heap the owner's ruling (allocation only at
open, heap at open zero) does not take. The owner pool and the instruments stay process statics.

## 4. What does not change

The C ABI's surface and every door's answers; the static images' tables except as each step
removes one; the TLS library's own tables; core's `RawWakerVTable`s (`FD_WAKER`, the executor's
`NO_CELLS`), which `core::task::Waker` requires as a static table; the compiler's panic
`Location`s.

## 5. Order and verdict

Steps land as they are ready, each with its tests green, its measured deltas in its register row,
and the old path deleted in the step that adds the new one. Order: RL-1, RL-2, RL-3, RL-4, RL-5,
RL-8; RL-7 when the generator moves. The coordinator measures the shared library's sections
at each tip. The replacement is judged when finished: `.data.rel.ro` and `.rela.dyn` of wz's own
share at zenoh-pico's level, static RAM not grown at any step, no table form kept beside its
replacement.

## 6. Tests

- RL-1: every constant's door reads its id with no schema through `encoding_view`, an owned
  encoding of a constant holds the mark and is never let go to a pool, a pooled encoding's handle is
  never read as a mark, a dropped encoding keeps its constant, the table holds no address (its words
  are the marks), and a schema set on a constant moves it into the pool.
- RL-2 and later: named with each step.
