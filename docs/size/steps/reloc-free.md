# The packaged C library with no pointer in its constants

Status: design, 2026-12-19, replacement **RL** of the register (`deploy/size-steps/register/RL.toml`)
and its steps `RL-1` ... `RL-9`, on `13619cd1a8`. Image: the shared C library (the pico C ABI over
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
| dyn closure vtables (`FnOnce`/`FnMut`/`Fn`, 20) | ~900 | ~60 | a call by its code address (3.2.2) | 0 | RL-9 |
| `WireWrite` vtables (14) | 448 | 14 | a call by its code address (3.2.1) | 0 | RL-2 |
| other one-method trait vtables (`PieceOut`, `InTurnSink`, `OtherSets`, `MemberReplies`, `FaceRows`, `DrawsEntropy`, ...) | ~800 | ~25 | the one implementor named (3.6.1) | 0 | RL-8 |
| many-method trait vtables (`PlaceIo`/`PushIo`, `SendTo`, `FaceSets`, `SceSink`, `FormOut`, `ReplyOut`, `LinkReadiness`, ...) | ~3,100 | ~200 | the one implementor named (generic) where a build has one, a match of the few where it has several (3.6) | 0 | RL-8 |
| `wz_capi_pico::encoding::VIEWS` (53 views of 40 B, each its own handle) | 2,120 | 53 | the constant's mark in its handle word (3.1) | 0 (+456 `.rodata`) | RL-1 |
| `erased_socket` tables (`AppStream`, `AppDatagram`, `TlsStream`, `PosixTcp`, `UdpLinkSocket`, 240 B each) | 1,200 | ~150 | a match of the place's types (3.3) | 0 | RL-3 |
| `locator_grammar` option table | 800 | ~100 | one text of the names and their offsets (3.4) | 0 | RL-4 |
| `[&str]` arrays (30) | 960 | 60 | one text and offsets (3.4) | 0 | RL-4 |
| `switch.table` (made of a `match` that answers a `&str`) | 656 | 82 | one text and offsets (3.4) | 0 | RL-4 |
| scout port's call table | 96 | 7 | the port's calls by name (3.3) | 0 | RL-3 |
| pico entity descriptors (`*_FACTS`, entity statics, `*_DEFAULTS`) | ~400 | ~40 | a row of plain values; the order function a match (3.5) | 0 | RL-5 |
| codec `*_EXTENSIONS_ADMIT` (10 x 64 B, generated) | 640 | 20 | asked of the code generator (3.7) | 0 | RL-7 |
| small fn-pointer structs, slice tables | 400 | ~30 | read with the step that owns each | 0 | RL-2, RL-5 |
| panic `Location`s | 72 | 3 | kept: the compiler's | 72 | - |

Writable statics:

| item | RAM B | replaced by | after | step |
|---|---:|---|---:|---|
| `wz_capi_coop::engine::owners::PROCESS` (`OwnerPool`) | 1,552 | its places as many as the build states (3.8.1); who owns a face said once, in the session's rows (3.8.2) | about 74 B a place, less 24 | RL-6 |
| `wz_node_time::instruments::PROCESS` | 200 | read in 3.8: kept only where the C ABI's contract names a process-wide instrument | 8 or 200 | RL-6 |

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

### 3.2 A call by its code address (RL-2, RL-9)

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

Not this step's: the 43 `TableCall` tables, which PC-5 deletes with the lock they are lent to; a
callee in a file PC-5 changes (`app_transport.rs`, `app_link_table.rs`, the engines'
`app_link.rs`, `program_port.rs`) waits for PC-5 to land.

#### 3.2.1 The writer a send hands over (RL-2)

- **Read.** On the shared library of `pico-api-coop-nostd` (the coordinator's build on
  `d9c30d7c65`), `.data.rel.ro` is 4,936 B: 40 trait tables hold 1,840 B, and the rest is the
  codec's generated sites, the pico doors' descriptors and `&str` tables, which RL-4, RL-5 and RL-7
  hold. `WireWrite` has 7 tables there (224 B, 7 relocations), one per writer type:
  `WrittenDeclaration`, `InterestOf`, `ResponseFinalOf`, `RequestWriter`, `ResponseWriter`,
  `PushWire` and the multicast publication's closure. 49 places take a `&dyn WireWrite`.
- **Form.** The writer handed over is the borrowed callee of 3.2: a type `thin_fn!` declares for
  `Fn(&mut Layout<'_>) -> Result<(), CodecError>`, made where the writer is made. The trait, its
  blanket implementation over closures, and `write_body` on `dyn WireWrite` go. The stack bound's
  rule for the call through the writer (`deploy/stack_call_contracts.json`, `tx-encoder`) names
  the thin type's `call` instead.
- **zenoh-pico.** `_z_network_message_encode` (`src/protocol/codec/network.c:595`) is one
  `switch` on the message's tag; no writer is handed over. wz hands one over because the send place
  counts the bytes before it lends them (`try_encoded_len`) and writes them after; the thin
  callee keeps that order with no table.
- **Deleted.** `trait WireWrite` and its blanket implementation (`tx_buf/encode.rs`),
  `impl dyn WireWrite + '_`, every `&dyn WireWrite` parameter, and the 7 `impl WireWrite for`
  blocks, each a function the thin type is made of.
- **A message's own writer, called directly.** A writer made of a closure that calls the message's
  writer (`|out| write.write_wire(out)`) calls twice: the thin type's function is the closure's
  body, which calls the writer. That cost the put path about 4 instructions an operation against
  the table it replaced. `WireWriter::of(message, T::write_wire)` makes the thin type of the
  message's address and its writer's own function (`WriteOf<T>`), so the call through it is the
  writer itself. Six of the seven sends whose writer is one type's `write_wire` are made so (a
  reply, a Push and its frames, a declaration, an interest, a final response). The query keeps
  its closure: handed over as itself, its writer grew each get's send to a face by about 690 B on
  the DLL images. A get's send to a face is one body (`#[inline(never)]`) for the walk over the
  faces and the leg sent after a take. Deleted: the six closures that only called `write_wire`.

#### 3.2.2 Borrowed closures (RL-9)

- **Read.** 13 closure tables in the same library (576 B): `write_walked`, `zp_start_admin_space`,
  `step_session`, `tell_miss`, two of `Session`'s methods, `SessionLinkActions`, `zbuf_run` twice,
  `write_fragment`, the `&mut dyn FnMut(&[u8])` forwarded as `FnOnce`, and two the symbol table
  does not name. The library's crates borrow a `dyn FnMut` or `dyn Fn` at 447 places
  (`group_transport.rs` 31, `interfaces.rs` 23, `erased_socket.rs` 13, ...), most of them inlined to
  a direct call where the build has one closure.
- **Which signatures.** A borrowed callee's signature moves when a closure table of it is in any
  one of the four images (`nostd`, `pdef`, `api`, `ship`) or the shared library: inlining differs
  from build to build, so one image does not decide. A signature that moves, moves in every crate
  in the same step, its definition, every implementor and every caller, and its old form is left
  nowhere. A borrowed `dyn FnMut` or `dyn Fn` that makes a table in none of them is not touched:
  the step's cost is the table, a parameter the compiler resolves to a direct call makes none, and
  a named type there adds a type per signature for no byte. A receipt that later shows a table of
  an untouched signature moves that signature by this same rule.
- **Not borrowed.** A callback the program hands to be kept (`zp_start_admin_space`'s queryable,
  `'static` and `Send + Sync`) is owned: it is not this step's.
- **The code generator's.** `RunWalk::each` (`&mut dyn FnMut(&[u8])`) and the closure
  `write_walked` hands it are in `sce_forge_runtime`; the trait is the generator's, so its form is
  asked of it, and wz's `Run` keeps its `RunWalk` implementation until then.
- **Form.** The macros of 3.2, one type per signature; a second type of one signature is folded
  into the first (`CallbackBody` into `thin_call::Step`). A generic `impl FnMut` parameter is not the
  form: it copies the callee's caller once per closure, where the thin type keeps one body.
- **zenoh-pico.** A callback is a function pointer and its `void *` argument, held in the
  closure value (`include/zenoh-pico/session/session.h:82`); no constant table.

The signatures, read on the size receipts of the step's base (`nostd`, `pdef`, `api` at
`4f6cff8d78`, `ship` at `bb4f2f248d`): a column is the bytes of each `call_once` shim a table of
the signature points to, `-` where the image has none.

| signature before | type after | table's closure | nostd | pdef | api | ship |
|---|---|---|---:|---:|---:|---:|
| `Run::each(&self, &mut dyn FnMut(&[u8]))` | `thin_call::OnBytes` | `Layout::zbuf_run` | 8 | 8 | 8 | 8 |
| `InTurn` = `dyn FnMut(&[u8]) -> Result<(), CodecError>` | `tx_buf::InTurn` | `write_fragment` | 101 | 101 | 101 | 110 |
| `EventSink::sends(.., &mut dyn FnMut())` | `thin_call::Step` | `step_session`, `send_keep_alive` | 121, 141 | 117, 142 | 117, 142 | 117, 145 |
| `CallScope` = `fn(&mut dyn FnMut())` | `thin_call::Step` | `tell_miss` | - | - | 23 | 23 |
| `end_answer`'s `&dyn Fn() -> (Option<usize>, Option<QosLevel>)` | `FinalDue` | `send_final`, `answer` | - | 33, 45 | 33, 45 | 33, 60 |
| `Sources::meet`'s `&mut dyn FnMut(usize, &V) -> bool` | `MayGo` | `meet` | - | - | 10 | 12 |
| `&dyn Fn(&Criterion) -> bool` (the local half of a match) | `LocalMatch` (`thin_call::Consult`) | `declarations_of_record` | 3 | 3 | 3 | 3 |
| `CloseDrain::sleep_us`, `&mut dyn FnMut(u64)` | `faces::SleepUs` | `engine::sleep_us` | - | - | - | 8 |
| `RunWalk::each`, the generator's | asked of it | the forwarded `FnMut(&[u8])`, `write_walked` | 13 | 13, 53 | 13, 53 | 21, 72 |
| `shared_queryable`'s kept `Fn(&QueryRef, QueryRow, QblId)` | owned, not moved | `zp_start_admin_space` | - | - | 48 | 48 |

- **Deleted.** For each moved signature, its `&mut dyn FnMut` / `&dyn Fn` parameters, fields and
  aliases in every crate (`Run::each`'s, `type InTurn`, `EventSink::sends`'s, `CallScope`'s,
  `end_answer`'s, `meet`'s and `vacant_slot`'s, `LocalMatch`'s every `&dyn Fn(&Criterion) -> bool`,
  `CloseDrain::sleep_us`'s), and `ffi::CallbackBody`, a second type of `thin_call::Step`'s signature.

#### 3.2.3 The closures left (RL-9b, RL-9c)

Read on the shared library of main `8a91d32cad`: 7 closure tables, 296 B of `.data.rel.ro`. Each
becomes a thin callback by the rule of 3.2.2, its signature moved in every crate at once.

| closure | B | thin type | step |
|---|---:|---|---|
| `Peers::declares_at` | 40 | `OnFace` | RL-9b |
| `Dispatch::lend_push` | 40 | `OnFace`, `OnRetracting` | RL-9b |
| `Dispatch::step_link_answer` | 40 | `OnLinkInterest`, `OnOwedInterest` | RL-9b |
| `Session::reached` (2) | 48 + 48 | `HoldSession`, `MakeSet` | RL-9c |
| `direct::refuse_with_reason` | 40 | `OnUnit` | RL-9c |
| `StreamFlow::receive_lent` | 40 | `OnDatagram` | RL-9c |

`receive_lent` is on the path of a message received over a socket that lends (lwIP's, a `dtls/`
link's): the call stays one call by address, which was read out of the closure's table and is now
handed. The other three are passed at a session's start, at its owners' and at a refused link.

### 3.3 The socket a place holds, matched (RL-3)

`erased_socket`'s table is made only where a place holds two or more types of one flow
(`docs/size/steps/fixed-socket-calls.md`); the common row holds a plain and a secure stream, and a
datagram and a sealed datagram. There the holder keeps the type's rank in the place (one byte,
which it has room for beside the place) and each call is a match over the place's `OneOf` nesting,
each arm the type's own method, which the compiler calls directly. The table, `SocketOps` and its
forwarders, and the `dropper` of a type go; `OneSocket` keeps the identity. A type the place
does not name is not held: step 1 refuses it at the link's open, and step 3 makes the place state
its types so that such a hold does not compile. The scout port's call table is the same shape, one
implementor per build: it is called by its type.

#### 3.3.1 Every socket a place holds, by its rank (RL-3, step 1)

A place states the socket types it holds as its leaves: `OneStream`, `OneDatagram` (a stack's
`StackSockets` of one type a flow), and a serial line's `OneLine`, nested in `OneOf`. Each type
has a rank, counted across the nesting (`PlacedSockets::TYPES`, `rank_of`), and a holder keeps
its socket's rank in the byte beside the place where it kept the table's address. Every call
of the holder is `PlacedSockets::with_table`: a match over the rank whose arms each hand the
type's calls as a constant (`SocketOps::stream`, `datagram`, `line`), so the call in each arm
is that type's own function, called directly, and no table is laid in the image. A flow a branch
of the nesting holds no socket of is pruned with no rank read; a place that names one type for
the holder's flow has one arm, as it had one type before. The drop is the same match.

The set of types is now the composer's statement, not only their room. A socket of a type its
place does not rank is not held (`ErasedSocket::hold` answers `None`, the socket dropped there)
and the link's open answers `LinkOpenError::Unsupported`, with no panic: the place is the build's,
so no later try can hold it, and `Refused` (worth trying again) would have the session redial a
link it can never open. Every constructor of a link over a socket answers that `Result`
(`Opening`, `StreamFlow::over`, `framed`, `with_peer`, `initiator`, `acceptor` and their
`_in` forms, `link_over`). The program's transport holds a joined group's own socket, which its
place (`AppSockets`) now names; the stacks' groups are held as their own datagram socket and a
raw Ethernet group's socket is named by the composer that joins one (`capi-pico`).

Each composer states it in a test (`wz_capi_coop::held_sockets`): the sockets its stacks hold,
each read off the stack that holds it (`HeldSockets` of `IpLinks` names its datagram socket and
the streams of its two dials; `tls::dtls::held` and `held_sockets::app` the `dtls/` and the
program's sockets) or named by the features that compose a family beside them, each have a rank
in the composer's place. The tests are
`every_socket_the_builds_links_hold_has_a_rank_in_its_place` (`capi-pico`, `capi-c`, `zenoh`)
and `every_socket_the_links_hold_has_a_rank_in_their_place` (`capi-coop`, its `dtls/` composer).

Deleted: the holder's table pointer (`ErasedSocket::by`) and its read (`ErasedSocket::table`),
`Dropper` and `DropOf`, `SideOf` with its `ONE` and `HELD_TABLE`, the `dropper` of
`OneSocket`, and the assert that a held socket's type is ranked. `SocketOps` stays as the calls a
match hands, never laid. The scout port's call table is step 2.

#### 3.3.2 The scout port, by its type (RL-3, step 2)

The scout port's call table held seven call addresses and two layouts (96 B on the shared library).
The ABI names the sockets' type, and the engine holds the look, so a call by the type would put a
parameter on every session. A port is instead the one function of its type (`LookupPort`), handed by
value, an address the code makes. The call it is asked (`PortCall`) is matched inside it, each arm the
type's own method. The layout of a look's place is one of the calls,
and a constant for a build's regions (`lookup_place_of`).

What a look keeps lies first in its place and the sockets after it, at an offset that is the same for
every type: a session with a look reads its deadline each turn, and asks the sockets nothing for it.
No message passes through the port; a scout and an open's lookup do.

Deleted: `LookupPort`'s table and its forwards, `PortPlace::beside`, the port as a `static`.

#### 3.3.3 A place that states its types (RL-3, step 3)

Step 1 reads a socket's rank at run time (`rank_of` compares `TypeId`s), so a hold of a type
the place does not name is found at the open. A place of role-ranked types makes it the
compiler's: each family's stack names the role its socket fills (`Role<R>`, with an associated
`Socket` and a constant `RANK`), the composer's place implements the roles of the families it
composes, and a hold is `ErasedSocket::hold::<R>`, its rank the role's constant. A stack whose
role the place does not implement does not compile. Stable Rust gives no other form: a generic
`OneOf` membership overlaps (coherence), an index parameter is unconstrained through the generic
holders (E0207), and `TypeId` is not comparable in a constant.

The replacement is complete only with this step: a hold of a type the place does not name does
not compile, and step 1's refusal at run time, the `Option` of `hold` and the
`LinkOpenError::Unsupported` answers of the constructors that carry it, is then a body to delete.
The composers' tests of step 1 then hold by construction and are deleted with it.

### 3.4 Names as one text and offsets (RL-4)

A table of `&str` holds an address and a length per name. The names of a table become one
`&'static str` (one literal, read in place) and a table of `u16` ends: the name `i` is
`TEXT[END[i-1]..END[i]]`. A `match` that answers names is written as an index into such a table,
so the compiler makes no `switch.table` of addresses. The `locator_grammar` option table keeps its
facts per option as integers beside the offsets.

#### 3.4.1 The config document's members (RL-4, step 1)

Read on the Linux build of the packaged library (coordinator's reading, 2026-12-22): the members a
pico config's document walk knows (`wz-capi-pico/src/config_members.rs`) were seven tables of
`Member { name: &str, node: Node }`, 40 B a member with two pointers, `Node::Object` a slice of
the next table: 1,360 B and 768 B of `.data.rel.ro`, the largest two records tables of the image.

The tables stay as they are written, read only while the build is compiled: a `const fn` places
them as one `static TABLE` of plain values, every object's members together in one array named by
their first place and count (`u8`), and every name in one text named by its start and length
(`u16`, `u8`), a name the text already holds, whole or as part of another, named where it is.
The walk reads `TABLE`; nothing of it is relocated. A test reads the placed table back against the
written one, member by member.

Deleted: the walk's `&'static [Member]` and `&'static Member`, and every `Member` and `&str` the
image held for it.

#### 3.4.2 The names left (RL-4b, RL-4c)

Read on the shared library of main `8a91d32cad`, 272 B of `.data.rel.ro` in four places.

- **The runtime roles** (120 B). The table of the names `ZENOH_RUNTIME` takes is a match on the word.
- **The locator keys** (72 B). A `NumberKey` handed whole to its one reader is passed by the address
  of a constant. The reader takes the row's fields. A `WordKey` is read the same way, and its words
  are one text.
- **The path tasks** (48 B). Each kind's name is handed where the tasks of that kind are made.
- **The profiles** (416 B on `95561a512da`, RL-4c). `PROFILES` held each profile's id by its address beside its
  values. A profile holds its place in the table and its values, and `Profile::id` reads the ids'
  one text by that place.
- **Two lent texts** (32 B). A `&str` constant lent to a log line is a constant holding an address:
  one is formatted, the other copied to a local first.
- **Deleted.** `Role::ALL`, the table `KINDS`, the readers that took a key's row by its address,
  `WordKey::words` as a table.

### 3.5 Entity descriptors by index (RL-5)

Read on the shared library of main `f296cfbac0f`: 18 records of the pico doors (24 B each, 432 B of
`.data.rel.ro`) and 6 row shapes of the pools (32 B each, 192 B).

- **The doors.** A door's row (`SUBSCRIBER`, `QUERYABLE`, `TOKEN`, the listeners) held the address of
  its kind's `*_FACTS`, which held the address of the kind's order function. The row holds the facts
  themselves, plain values, and the door hands its kind's function beside the row (`Moves`): an
  address the code makes, in no table. A match over the kinds in the one body every door shares
  would name every kind's function there, and a program linked with the static library, which
  declares one kind, would keep them all.
- **The pools.** A kind's `RowShape` held the address of its drop. The drop is `RowKind::DROP`,
  handed by the typed table to the three operations that drop rows; the shape is plain values, and
  still says in its layout word whether the item is dropped.
- **The option defaults** (`*_DEFAULTS`) are read by RL-20 (3.5.1). They were taken to be in no
  table of that library; a count by symbol and relocation finds 24 there.
- **Deleted.** `AskOf` with its two function fields, the reference in `Declare::Entity`, the function in `Declare::Written`, `RowShape::drop` and `row_pool::drop_item`.

#### 3.5.1 The option defaults (RL-20)

Read on the shared library of `95561a512da` by symbol and relocation: 24 rows of 40 B in
`.data.rel.ro`, 960 B, each with one relocation, 576 B of `.rela.dyn`. A row held the struct's size,
its least size and a slice of its bytes, so the address of bytes that lay in `.rodata`.

The three lengths are 16 bits each and the bytes follow them in the same constant (`Laid`). A door
hands the writer the row's place, which the code makes, and the writer reads the length of the bytes
from the row. The writer is one body still, and it is handed one word as before.

| | `.data.rel.ro` | `.rela.dyn` | `.rodata` |
|---|---:|---:|---:|
| estimate | -960 | -576 | +144 |

Eleven of the rows are in the cell both libraries are judged in, 440 B of it: read, not measured.

RL-19, RL-4c and RL-20 together, 48a3e9f47b against main 9abbb284680: flash pdef -681, api -1,091,
nostd -342, RAM the same; `.data.rel.ro` of them -360, -640 and -120. `ship` and the shared
library's own sections are not measured.

**Deleted.** `Defaults` with its slice, `Defaults::of`, `Defaults::sized` and the `image!` the doors
wrapped their sets in: a row is made by `defaults!` alone.

### 3.6 Many-method traits (RL-8)

Read per trait before its step: a trait with one implementor in a build becomes that implementor,
named by a type parameter the composer already holds (the engine's `Session<..>` names every type
of its build); one with two or three becomes a match of an enum of them (`OneOf` is the place's
already). Each sub-step names the trait, its implementors per build, and the text its
monomorphised bodies add against the table's bytes it removes; a sub-step whose text grows past
what it removes is not taken.

#### 3.6.1 Traits with one implementor in the build (RL-8)

Read on the same library: each trait below has one implementor there, called through a table of
its own. "src" is the implementors in the sources (other builds' and tests'), "dyn" the places that
take the trait object. A trait whose only implementor in every build is the one named becomes that
type; one with others elsewhere is named by the type parameter its composer already holds (3.6).

| trait | methods | implementor here | src | dyn | defined in | B |
|---|---:|---|---:|---:|---|---:|
| `SendTo` | 5 | Answer | 7 | 27 | `wz-capi-coop/src/engine/replay.rs` | 128 |
| `FaceSets` | 10 | FaceTable | 2 | 10 | `wz-capi-coop/src/engine/registry.rs` | 104 |
| `QueryFace` | 7 | RecordsLent | 1 | 6 | `wz-capi-coop/src/engine/queries.rs` | 80 |
| `ReplyOut` | 5 | ByValue | 11 | 56 | `wz-session-core/src/query_sink.rs` | 64 |
| `HelloRecord` | 4 | Marks | 4 | 8 | `wz-session-core/src/scouting_host/window.rs` | 56 |
| `GroupPush` | 4 | GroupTx | 1 | 5 | `wz-capi-coop/src/engine/group.rs` | 56 |
| `ArenaMemory` | 3 | HostPages | 18 | 25 | `wz-capi-coop/src/arena.rs` | 48 |
| `StepClock` | 2 | GroupClock | 2 | 2 | `wz-session-core/src/group_step.rs` | 40 |
| `GroupRowPlace` | 2 | PeerRow | 0 | 3 | `wz-capi-coop/src/engine/group.rs` | 40 |
| `OtherSets` | 2 | BesideSets | 3 | 5 | `wz-capi-coop/src/engine/registry.rs` | 40 |
| `PieceOut` | 1 | SliceText | 3 | 44 | `wz-session-core/src/text_out.rs` | 32 |
| `DrawsEntropy` | 1 | Bare | 4 | 11 | `wz-runtime-coop/src/session_runtime.rs` | 32 |
| `FaceRows` | 1 | EngineRows | 2 | 4 | `wz-capi-pico/src/admin_space.rs` | 32 |
| `MemberReplies` | 1 | StageReplies | 4 | 2 | `wz-capi-coop/src/engine/replay.rs` | 32 |

Deleted per trait: the `dyn` places and, where the implementor is the only one, the trait.

Taken, each trait deleted with its places:

- `QueryFace`: the walk takes the read's one records type (`direct::ReadRecords`), whose methods
  are the trait's; `keep_query_keys` was `note_requests` again and goes.
- `GroupPush`: every send to a group takes `GroupTx`, its one implementor, by its own methods.
- `MemberReplies`: one method, so a thin callback of 3.2 (`thin_fn!`); the tests hand theirs as
  the product does, so no second implementor stays.
- `FaceRows`: named by a type parameter of the admin space's walk; its tests' rows are a slice, as
  no engine of theirs holds faces. As a thin callback it split the walk in two and grew the DLL.

Not taken by RL-8, by the rule of 3.6 (a step whose text grows past the table it removes is not
taken), or because the table is the structure. The form of 3.6.2 needs neither a copy of the caller
nor the implementor's type, so each is read again there:

- `SendTo`: seven implementors and every closure of a link's send in one build; named by a type
  parameter, the plan's walk would be copied for each.
- `ReplyOut`: an implementor in each crate that answers a query, several in one build.
- `PieceOut`: a blanket implementation over every `TextOut` beside two of its own.
- `ArenaMemory`: the arena keeps its memory as a value chosen at the open, by the program (3.6.6).
- `StepClock`: a step that reads with no clock would be a second instance of the read's walk.
- `GroupRowPlace`: a group's slot keeps a pointer to its row of the face table without the
  links' type, which only the erased pointer can name there.

#### 3.6.2 Every trait table left (RL-8b, RL-8c)

Read on the shared library of main `8a91d32cad`: 26 tables of wz's own traits, 1,408 B of
`.data.rel.ro`; `PooledSession`'s 80 B is RL-3's, so 1,328 B are here. Two forms, neither copying
the caller once per implementor:

- where the implementors are a closed set the callee can name, an enum of them, matched;
- else a thin callee (`thin_fn!`, `thin_fn_mut!`) made over the value (`over`): the value's address
  and one function, which matches an enum of what is asked. It is two words, as the `&dyn` it
  replaces is, so no field grows.

| trait | implementors here | B | form | step |
|---|---|---:|---|---|
| `InterestAnswer` | `LinkAnswer`, `MemberAnswer` | 144 | thin callee; the reach an enum | RL-8b |
| `KeyexprOut` | a row, `BoundedString` | 120 | enum | RL-8b |
| `LinkReport` | `ReportOut` | 64 | thin callee (`ReportRef`) | RL-8b |
| `ClockSources` | `ClockRegistry` | 48 | thin callee; the standing by its own address | RL-8b |
| `StepClock` | `GroupClock` | 40 | thin callee | RL-8b |
| `GroupRowPlace` | `PeerRow` | 40 | thin callee | RL-8b |
| `LegsOf` | `PumpRows` | 32 | thin callee | RL-8b |
| `SendClock` | `CoopTime` | 32 | thin callee | RL-8b |
| `SendTo` | `OnLease`, `Answer` (2) | 192 | a closed list of an operation's messages | S2V-1 |
| `FaceSets`, `FaceNodes` | `FaceTable` | 128 | the table named by a type parameter | RL-8c |
| `ArenaMemory` | `RegionHead`, `HostPages` | 112 | its calls in a value (3.6.6) | RL-8d2 |
| `LinkAdmission` | `LinkRegistry` | 72 | thin callee (`PlacedAdmission`) | RL-8c |
| `ReadySet` | `EpollSet` | 72 | its calls in a value (3.6.7) | RL-8d1 |
| `HelloRecord` | `Marks` | 56 | `Marks` named | RL-8c |
| `Transport` (TLS) | `Below` | 40 | the stream by its type (3.6.7) | RL-8d1 |
| `LinkQueueMemory` | `HostLinkPages` | 40 | its calls in a value (3.6.6) | RL-8d2 |
| `DrawsEntropy` | `DrawnShared` | 32 | its call in a value (3.6.7) | RL-8d1 |
| `BodyPlace` | `MaybeUninit` | 32 | stays: some 200 places name it, and the cell is won without it | |
| `OtherSets` | `BesideSets` | 32 | thin callee | RL-8c |

RL-8b deletes the traits of its rows with their `dyn` places, `LinkReport` apart: it stays the
interface a caller's report implements, and only its `&dyn` goes.

RL-8c, what each is on the way of:

- `FaceSets` is read by every Declare a peer sends and every get's leg. A build has one table of
  faces, so naming its type (`ControlParts`, `Peers`) makes the call direct where it went through
  the table, and copies no walk. `FaceNodes::names` is handed as a function by the one reader
  that has nodes (`Peers::naming`).
- `OtherSets` is asked where a matching verdict counts the other faces, of a declaration.
- `LinkAdmission` is asked by a link's handshake and its end; `HelloRecord` by a scout and an open's
  lookup. No message of an open session passes either.
- Two tables beside the traits go with them: a thread's boxed body (`BoxedBody`, 64 B, at a
  thread's start) and the `Display` of a dropped answer's log line (`Arguments`, 32 B).

Deleted: every `&dyn FaceSets`, `&dyn FaceNodes`, `trait OtherSets` with `BesideSets` and
`NoOtherSets`, `others_of`, the placed `&dyn LinkAdmission` with `as_link_admission`, every
`&mut dyn HelloRecord`, `Box<dyn FnOnce() + Send>` of a thread's start.

#### 3.6.3 A door's twin, by its inner function (RL-14)

Read on the shared library at `12b609b2c825` (coordinator's reading): seven exported names are
called from inside the library, each through its own cell of `.got` (56 B), since a call of an
exported C name is one the linker does not turn into a direct call. Six are the declares that state a
set of links, which their upstream twins ask for stating none; the seventh is the publisher's
matching listener, which its background door asks for. Each body is an inner function that both
doors enter.

#### 3.6.4 The formatter's builders and the no-op waker (RL-15)

Read on a disassembly of the shared library at `5ebc` and its `.data.rel.ro` at `12b609b2c825`.

- **The builders** (48 B, `PadAdapter`). One body names them, the `Debug` of an optional slice,
  and two log lines reach it: the Close a session sends and the one it receives, which name the
  peer by `{:02x?}` of its id's bytes. The lines name it as zenoh prints an id (`diag::PeerId`),
  through the one writer of hexadecimal digits, so the records of the two ends name a peer alike.
- **The no-op waker** (32 B). The let-go of a session gave its watch of the time base a waker that
  does nothing in place of its own. The watch is stopped (`TimeBaseWatch::stop`), which its drop is.
- **Not taken.** The four wakers left (128 B): a `RawWakerVTable` is a static by its type. Two of
  them, of one record (`READER_VTABLE`, `INPUT_VTABLE`), can be one with a mark in the pointer; that
  is a branch at each wake, counted in instructions before it is taken.
- **zenoh-pico.** A Close it receives is logged by its error code alone
  (`src/transport/unicast/rx.c:312`).
- **Deleted.** The `{:02x?}` of both lines, `Waker::noop` in the engine.

#### 3.6.5 The key set of no key (RL-25)

Read on the shared library at `e9f28af64ac7` (coordinator's reading), which is the first to hold a
closed key set: a table of link sets asks for one (`entity-link-table`).

- **The constant** (80 B). `KeyCatalogue::EMPTY` is the table a closed session with none held for it
  is gated by: five slices, four of them empty, which name no address, and the row of offsets of
  one zero, which does. One address has the whole of it laid out in `.data.rel.ro`.
- **The form.** The fifth slice is empty too. A selection's offsets are read past a key of the
  table (`KeyCatalogue::cell`), and this one has none, so nothing asked the row it held.
- **zenoh-pico** has no key set.
- **Deleted.** The row of offsets of the table of no key.

#### 3.6.6 A session's memory, held as its place and its function (RL-8d2)

A borrow of a trait's object points at a table of the type's calls, a constant that names their
addresses: `.data.rel.ro`, whatever it is made from. The same borrow as a value of a place and the
function its reader calls is made by code, which takes a function's address relative to itself, so
the library holds no table.

- **The memory of an arena** (`ArenaMemory`, a table for the host's pages and one for a program's
  region, 128 B) and **of a link's queue** (`LinkQueueMemory`, the host's pages, 40 B). Each is asked
  at an open, at a link's start or end past the first, and at a session's end: no message passes one.
- **The form.** `AnyMemory` and `AnyQueueMemory`: the memory's place, and one function that answers
  what is asked of it. Two words, as the borrow was.
- **No static holds one**, for a static that names a function is relocated in turn: the C ABI's
  constant of an open (`PRESET_OPEN`) no longer names its memory, which each open names.
- **zenoh-pico** calls `z_malloc` where it needs memory, and has no other to choose.
- **Deleted.** Every `&'static dyn ArenaMemory` and `&'static dyn LinkQueueMemory`, and
  `PresetOpen::memory`.

#### 3.6.7 A call lent as its place and its functions (RL-8d1)

The form of 3.6.6 for the borrows a turn, a record and an open make. The value lies in the reader's frame, or in the row that kept the
borrow's two words; no static holds one, for a static that names a function is relocated in turn.

| table | B | read by | now |
|---|---:|---|---|
| the TLS stream's `Transport` | 40 | a record sent or read | the channel's calls take the stream by its type; Mbed TLS, which calls back, is lent its place and two calls (`Lent`) |
| an executor with no task cell | 24 | a turn | the walks are compiled where the build has cells |
| `ReadySet` of a platform's set | 72 | an owner's turn | `AnySet`: the set's place and the one function that answers its six calls |
| the shared TLS identity | 32 | a session's TLS policy | the policy names the type its values are kept in (`Keeps`) |
| `DrawsEntropy` | 32 | an open's draws | `Drawer`: the source's place and one call |
| `PaceClock` | 32 | a paced fragment | a call by its code address (3.2.1) |

zenoh-pico's own link value holds its functions so (`_z_link_t`, filled as the link is made).

**Deleted.** `&dyn ReadySet` and its box, `&mut dyn DrawsEntropy` with `EntropyCount` and
`BareHandle`, `&mut dyn Transport` of the channel, `Shared` of the TLS policy, the executor's
`NO_CELLS` with the three walks over none.

### 3.7 Generated tables (RL-7)

`ChainAdmit` holds a slice of the identities a chain knows and a reference to its rules; the code
generator writes it. The ask to the generator's owner: lay both inline in the admission (the
identities are at most a few, the rules one per chain), so the generated static holds no address.
No wz body changes for it here.

#### 3.7.1 The site of a chain as a number

A chain's site holds two names, its codec's and its field's, so its table holds their addresses:
1,424 B of `.data.rel.ro` in 30 tables and their rules. The generator's next form holds a site as one
32-bit digest of the two names and keeps the names in a text an image holds only where it asks
for them (`site_names`). What changes here with the pin that carries it:

| shape | places | what the place becomes |
|---|---|---|
| `ChainSite { codec, field }` written by hand | none; the 32 files that write one are generated | generated again |
| `site.codec`, `site.field` read | `ext_admit/chain.rs` `carrier_of`, which matches `site.codec` against thirteen names | a match of `site` against the generated constant of each codec, `PUSH_EXTENSIONS_SITE` and so on, each arm under its codec's feature |
| `ChainSiteRule::new(&site, ..)`, a `ChainTables` or a `SetBody` by hand | none | |
| a site taken and passed on | `ext_admit/chain.rs` `show`, `refuses`, `take`, two `ChainHook::entry`; `wz-codecs` `Observer` | nothing: a site is taken by value already |

Each of the thirteen codecs has one chain, `extensions`, so a match on the site says what the match
on the codec's name says. No place writes a site's names for a reader, so no image asks for them and
the text of the names is in none: `carrier_of` is in the packaged library (`ext-body-rules`), and it
compares numbers. The views it is shown are read apart from one another, so the sites it tells apart
are held apart beside it by `chains_apart`, over the `_CHAINS_MET` of each codec it names.

### 3.8 Process-wide state (RL-6)

Owner ruling 2026-12-19: one engine, allocation only at open; process-wide state belongs in the
open-time context unless the C ABI's contract requires a process static. The owner pool is shared
by every session of the process by design (one receive pool, as upstream's receive runtime) and
outlives any one session, so it stays a static: a pool made on the heap at the first open moves
its bytes from `.bss` to the heap and takes none off (withdrawn, 2026-12-21). What the step takes
off is the pool's own body: its places, and the second and third copies it keeps of who owns a
face. The instruments are opened by a door of their own, before any session; whether that door's
contract names a process-wide instrument is read in the step, and cited there, before it is moved.

#### 3.8.1 The pool's places, as many as the build states (RL-6, step 1)

- **Form.** `MOST_OWNERS` is the limit `MOST_RECEIVE_OWNERS` (`deploy/wz-config.toml`, Kconfig
  `CONFIG_WZ_LIMIT_MOST_RECEIVE_OWNERS`), default 16, the bound the pool had. The per-owner arrays
  and the state's slots are that many places. The width is a policy apart (owner's ruling
  2026-12-22): the program's name, else `ZENOH_RUNTIME`'s rx workers, else 2, whatever the host's
  CPUs (`OwnerPool::width`), as upstream's receive runtime has two workers unless the variable
  names more. A width named past the places is refused, not narrowed: `name_read_team` answers
  `ReadTeamRefused` and keeps the width it had, and an open under a variable that names more
  answers `RuntimeVariableRefused::PastPlaces`, as every open after it. On a host of three CPUs or
  more the default width is 2 where it was the CPUs; the test that holds it is
  `the_pool_is_two_wide_where_nothing_names_a_width_whatever_the_cpus`.
- **zenoh-pico.** No pool: each session's transport runs its own read task
  (`src/transport/unicast/read.c:379`), as many as the sessions; `[limit.pico]` says so.
- **Bytes.** The default images hold no pool (no `read-team`): 0 B. A build with the pool holds
  about 74 B a place (34 B of per-owner words, 35 with `driven-reader`, and a slot of about 40 B):
  a profile that states 2 takes about 1,036 B off, and runs the default width; a program or
  variable that names more is then refused at the name or the open.

#### 3.8.2 Who owns a face, said once (RL-6, step 2)

The pool records which owner holds a face three times: the row's mark in the session's record
(`Owners::give`, `owns`, `hand`, `release`, an atomic word a row in the session's own memory),
the pool's `Slot::faces` (a `Vec<Face>` a place, under the pool's lock), and the owner's
`OwnerLoop::entries`, which `OwnerPool::sync` rebuilds from the second at every change of the
owner's share. zenoh-pico keeps one list, its transport's `_peers`
(`include/zenoh-pico/transport/transport.h:230`), which its read task walks.

- **Form.** The row's mark is the one record. A giver marks the row (`Owners::give`) and tells
  the owner; the owner takes in the rows of the registered runs marked its own, each held in its
  set by the owner itself; `choose` counts an owner's faces by the marks of the registered runs'
  rows (at most `MAX_FACE_SETS` a run, read only at a give). A per-place count of faces would be
  a second copy and is not kept unless a measured cost asks for it.
- **The wait entry (`on`).** The entry a set holds is not always the face's present one: a
  group's entry can change while the face is owned, and the owner's turn finds that by comparing
  (`direct.rs` `own_pass`, `group_entry(..) != Some(owned.on)`) and gives the face back. So the
  entry held is the owner's own fact, kept beside its set in `Owned::on`, and set by the owner's
  own hold: the owner reads the face's present entry from the session (`site.facts().wait()`, the
  value `give_owner` reads today) when it takes the row in, and holds that. A hold the set refuses
  releases the mark and gives the row back to the seat, as a refused give does today.
- **Ordering.** The giver's mark is a `Release` store (`Owners::give`) before the share's
  `fetch_add(Release)` (`OwnerPool::tell`); the owner loads its share with `Acquire`
  (`owner_turn`) before it loads the rows' marks with `Acquire`, so a share seen moved shows
  every mark made before it.
- **A stuck owner's faces.** `take_stuck` moves a face by the row's mark alone
  (`PooledSession::hand`, a compare-exchange under the row's read slot, as today); the taker holds
  the face in its own set at its next take-in. The stuck owner, back from its turn, finds the row
  no longer marked its own (`own_pass` asks `owns` before each face's turn, as today) and lets go
  of its own entry. Until then the link is held in both sets, which only the stuck owner's set, not
  waited on while it is stuck, holds in excess.
- **Stop and reclaim.** `reclaim` releases the calling owner's marks of the run
  (`Owners::release`) and moves its share, so its set lets go of them at its next take-in (the
  owner's loop is below on the same stack); it waits until no row of the run is marked (the marks
  read in place of `holds_of` over `Slot::faces`) and none is on its way back, every other owner
  giving its rows back as it finds the run over (`own_pass`, `wait_ms: None`). A run with no row
  marked and none on its way back leaves the register at the next take-in or wait of a stop.
- **Deleted.** `struct Face`, `Slot::faces` (a `Slot` keeps its thread alone), the rebuild in
  `OwnerPool::sync` from `Slot::faces`, `held` and `holds_of` over `Slot::faces`, the
  `slot.faces` moves of `take_stuck` and `reclaim`, and the hold made by the giver in `give_held`.
  `Registered::faces`, a count of the same marks, goes as well; what the marks cannot answer, a
  give-back under way after its marks were released, is `Registered::leaving`, the rows released
  and not yet back in the seat, which a stop waits on.
- **Bytes.** Static: a `Vec`'s 24 B a place, 384 B at 16 places, 48 B at 2. Heap: a `Face` of
  40 B (three words and a 16 B `WaitOn`) for each owned face, in a `Vec` a place whose first
  growth reserves four. Read from the types, not measured.

#### 3.8.3 No allocation of the pool after the open (RL-6, step 3)

Read off `crates/wz-capi-coop/src/engine/owners.rs` and its callers against the owner's rulings of
2026-12-19 (every byte reserved at the open; a host takes from its OS at the open only) and
2026-12-22 (a receive width of two, apart from the capacity, a width past the capacity refused at
the open). The coordinator gave this step the lines `docs/c-abi-no-heap-pools.md` section 10 had
classed P for the pool (`engine/owners.rs`, the reach in `engine/direct.rs`, the ready set and the
driver's box in `engine.rs`); section 10 marks them as repaid here. Line numbers are of this
branch's base.

| where | what is allocated | when | form after | step |
|---|---|---|---|---|
| `direct.rs` `reached` :9786 | `Arc::new` of a hold of the engine, as `Arc<dyn PooledSession>` | every give and owe whose run is not registered | the session's counted hold (`KeptHold` of its `Shared`) beside the engine's address and one function of the pool's calls, a thin callee as 3.2 | 1 |
| `owners.rs` `seat` :1927, `owe_held` :1118 | `register.push`, `state.owed.push` | a give of a run not registered; a seat's owe | two run places and an owed word in each session's engine, made at its open and linked into the pool's list under its lock | 2 |
| `owners.rs` `sync` :1475, `reclaim` :1784, :1812 | the `unheld` lists and the two lists of the owed's partition | every change of an owner's share; every stop | none: a run taken off is let go of after the lock, one at a time; the owed word cleared in place | 2 |
| `owners.rs` `sync` :1506, :1520 | `entries.push`, `entry.mine.faces.push` | a row taken in | each row's own record (`Owned`) in its run place, the owner's by its mark; the owner walks the pool's list | 3 |
| `owners.rs` `spawn` :1303, :1306; `engine.rs` `ready_set` | the stack's set (`AnySet`) and the box of it | an owner's first thread, after the open | made with the owner, by the open | 4 |
| `owners.rs` `spawn` :1318 | the owner's thread | a give or an owe that found every owner holding a face, a blocked owner, a turn while every other is in one; again after each linger | the width's owners made by the open that first needs them, kept while a session is in the pool | 4 |
| `owners.rs` `start_made` :831, `drive_owners` :801 | a box of each owner handed to the driver; a box of the driver | each owner made; the program's call | handed by the open that makes them; the driver kept by value in the pool's place | 4 |

`owners_waker` (`direct.rs` :9958) is made once, by the open (`engine.rs` :14739), so it is within
the rulings and stays.

The steps, each landed as it is ready with its tests green, step 4 before step 3:

1. **The reach.** `PooledSession` stays the trait a session answers the pool by, called by its type:
   `Reach::of::<S>(hold)` keeps the hold and the one function `calls::<S>` that matches the pool's
   call (`PoolCall`) onto the trait's method. Deleted: `Arc::new` in `reached`, every
   `Arc<dyn PooledSession>` (`Registered::reach`, `Owed::reach`, `Entry::reach`,
   `SessionReach::reach`'s result) and `PooledSession`'s table.
2. **The register in the sessions.** A session's `PoolSeat` in its engine: two run places (the run
   that gives and one on its way back; a give of a third run is refused and the face stays with
   the seat, as a give that finds no owner does now) and the owed word (`by`), linked into the
   pool's list at the session's first give or owe and unlinked by its last reclaim. Deleted:
   `State::register`, `State::owed`, `seat`, the `Option<Registered>` returns of `given_back` and
   `unmarked` with the `unheld` lists, the owed's partition.
3. **The owner's faces in the row's word, after step 4.** What an owner keeps of a face
   (`Owned`: its row, the entry its set holds it by, room, owed) goes. The row is its index; the
   entry is read again from the face under its slot (`facts().wait()`, `group_entry`), as two
   rules make it the one the set holds: a turn that changes a group's entry lets the old one go
   in that turn, and an owner taking a row lets it go from the set of the owner before it at its
   first turn of the row, under the slot. What is left is who holds the row in a set, room and
   owed: 10 bits in the row's word in `Owners::of_row` (the run's mark narrowed to 14 bits), so
   the step adds no byte at any count of rows or owners. An owner walks the pool's list by
   number, a hold of the next session taken under the lock and its rows turned with the lock let
   go of. Deleted: `OwnerLoop::entries`, `Entry`, `Owned`, `OwnedRun::faces`, the path tasks'
   `given` and `faces` lists (`path_tasks/reads.rs` :43, :46). Proved first: a face's wait
   entry is not cleared before its owner let go of it, and every `ReadySet`'s `let_go` holds
   from another thread; where one fails, the entry stays in a room of the session's arena.
   The run's mark is compared in the row's word (`owns`, `release`, `marked_by`), so a mark of
   run r+2^14 reads as run r's. The window is not bounded by a count of runs: an owner blocked in
   one callback keeps its list of run r while the session stops and starts any number of times, a
   row taken from it (`take_stuck`) can come back to it in a later run, and its pass reads the
   mark again with no full check after the callback; 24 bits leave the same window, only wider.
   The step closes it by width, not by bits: every compare outside the pool's lock is made with
   the run checked current in full (`run_over`, the engine's word) after the row's slot is taken,
   and every one under the lock against the seat's runs in full. Its test: an owner blocked in a
   callback of run r, the session moved to run r+2^14 and the row given to that owner again, whose
   next pass does not turn it as run r's. Both checks hold at 24 bits already, over the seat's
   places: an owner's pass by `Session::owns_now`, the lock's side by `seat_run`, which places no
   run the marks read as a placed one, and by `PoolSeat::holds`, which `leave` asks before it
   releases a mark. The step narrows the mark under them.
4. **The owners at the open.** The open of a session whose faces go to the pool makes the owners
   the width names that do not run, each with its set made by that session's stack (threads, or
   owners handed to the driver), and refuses a width past the capacity (the 2026-12-22 ruling). An
   owner holding no face waits until it is told; the owners end when the last session leaves the
   pool, under its lock, so an open meanwhile keeps them. Deleted: the linger (`LINGER_MS`, the
   `lingered` reading, `end` at a linger), the owner made where every owner holds a face
   (`choose`), where every owner is in a turn (`turn_begins`, `owe_held`) and beside a blocked one
   (`block_here`), and `spawn` outside the open.
4b. **The pool's places laid at the first start, as many as the width.** The width is fixed by
   the first start that gives faces to the pool (4 made the owners there), so the places past it
   are never used: of `owners::PROCESS` (1,064 B of `.bss`, 16 places), 816 B are the
   per-owner arrays and slots at the capacity (`sets`, `turning`, `words` 8 B, `shares`,
   `turns` 4 B, `live`, `blocked`, `made` 1 B, a `Slot` 16 B on Linux: 51 B a place, 816 B)
   and about 248 B the lock, the wait, the list's head and the settings. The static keeps what a
   program states before any start and a word naming the pool (`OwnerPool`: the pool's word, the
   width named and read from the variable, the read spin, the driver, and the variable's reading
   behind its lock). The first start lays the pool for the width it resolves (`OwnerPool::lay`:
   its lock, its wait and list in `Laid`, a `Place` and a `Slot` for each owner, made by that
   open) and publishes it in the word; it is kept for the process, as upstream's runtime pool is
   a static made at its first use
   (`commons/zenoh-runtime/src/lib.rs` @ `pub static ref ZRUNTIME_POOL: ZRuntimePool = ZRuntimePool::new();`)
   and each runtime in it built once (`OnceLock<Runtime>`). zenoh-pico keeps no pool: each
   session's read task is its own thread, made by its start, and its library `.bss` is 1 B. A
   width named after the pool is laid, past its places, is refused as a width past the capacity
   is (`ReadTeamRefused::most` the places laid); one within them is kept, and its owners made at
   the next start, as 4 makes them. The two tests that widen a pool of one after its start
   (`a_turn_stuck_in_a_callback_holds_its_own_face_and_no_other`,
   `a_wait_counted_for_faces_that_moved_ends_with_the_move`) start it at two, named one wide
   while their faces are given, and two wide again. A test of the C ABI that widened the
   process's pool once its listener had started (gone since, its fact held in the engine's own
   tests) named the width before it, in a process of its own (`wz_host_test_support::child_test`), as a width
   fixed at the first start is a process's, which a test beside it in one process could fix first.
   Unlike the form withdrawn in 3.8 (the pool on the heap at the capacity, its bytes moved and
   none taken off), the places past the width are taken off. Estimated from the layout, measured
   at the step's tip: `.bss` -1,032 B, the heap of a process whose session starts a pooled read
   +318 B at the default width of 2 (216 + W x 51 B), net -714 B; of a process that starts none,
   -1,032 B. `.bss` falls from 1,944 B to about 912 B, under the RW page it overflowed by 632 B.
   `instruments::PROCESS` (200 B) stays a static: its registry of clocks is read by every node
   reading the time, with no handle (`wz_node_time::instruments::epoch`), which is the contract
   of the clock-source doors, and the 632 B are paid by the pool alone. Deleted: the capacity's
   arrays of `OwnerPool` and `State::slots` in `.bss`, and `Held` with its making at the first
   lock (the pool is made whole by the start).

What step 4 changes in the tests, each rewritten to the new rule and none deleted:
`owners_are_made_as_faces_come_and_never_past_the_width` (owners are the width's from the open,
never past it), `a_call_owed_while_every_owner_is_in_a_turn_is_made_by_another` (by the second
owner the open made, not one made for it), `an_owe_with_no_owner_to_be_had_is_refused` and
`a_thread_the_host_refuses_leaves_the_face_with_an_owner_or_its_seat` (the host refuses at the
open), `a_callback_that_marks_its_owner_blocked_has_its_other_faces_taken_at_once` (taken by an
owner not in a turn, no owner made beside it),
`a_driven_pools_owners_are_its_drivers_and_turn_their_faces` and
`an_owner_its_driver_drops_gives_its_faces_back` (handed at the open). A blocked callback while
every other owner is in a turn now waits for one of those turns to end, where it had a new thread:
upstream's `block_in_place` makes one after the start, which the rulings refuse. The listening
host holds both sides: `a_callback_that_marks_its_wait_leaves_its_owners_other_face_to_another`
(two owners wide, the other owner takes the face) and
`a_callback_that_marks_its_wait_in_a_pool_one_wide_leaves_its_other_face_to_its_end` (one wide,
the face waits on its blocked owner, no owner made). The cost in a
process: the width's threads (two by default) stand from the first open of a pooled session to the
close of the last, idle where no face is given, where they were made at the first face and ended a
second after the last; each step's register row records the RSS of the listening host's test
beside the images.

### 3.9 The imports of the C in the library (RL-16)

- **Read** (coordinator's reading at `12b609b2c825`): Mbed TLS and the channel's C call the host's
  functions through stubs, each with a word of `.got.plt` beside the word of `.got` the Rust side
  calls the same function through. Compiled with `-fno-plt` the library loses 64 B of the first and
  gains 1,792 B of code.
- **Form.** `crates/.cargo/capi-bind-now.toml` binds the shared library at load (`-z now`), and the C
  follows that argument (`wz_cdylib_build::target_c_no_plt`), as it follows Control Flow Guard's. It
  is a part of the package form (`RELEASE_FORM`), so the zenoh-pico reference is built with both.
  x86-64 Linux alone: another linker leaves a call to the library's own function reading the table.
- **The static library** the same command writes holds the same C, which any linker takes. A build
  that does not name the file, an MCU image's among them, is as it was.

### 3.10 The instructions the steps added (RL-17)

- **A path's tasks.** With the table of their names gone, `PathTasks::of` calls one closure for each
  kind of task, and each call walked the session's paths. An open whose paths ask no task calls it
  no more.
- **The verdicts of the write filters.** Nearly every turn finds them where they stand. The compare
  is in line at the callers of `publish_verdicts_at`, and the body that writes them
  (`write_verdicts_at`) is called where an input moved, so an idle turn pays no frame of it.
- **A turn that reads no verdict.** With the faces' table a type, the compiler copied
  `read_matching` into `serve_session`, `declare_row` and `undeclare_row_as`; in
  `serve_session` its frame is 0x58 where it was 0x28 and two values are spilled on every turn. A
  turn calls it out of line (`read_matching_in_turn`); the doors keep it inlined, where it saves
  the call's 45 instructions for 21 to 28 of its own.
- **The declaring doors owe nothing.** A subscriber's declaration is 12 instructions under
  12b609b2c825's, which the counts by function here are read against.
  `subscriber_on` (+38) and `subscriber_order` (+28) are `zext_declare_subscriber` (35) and
  `order` (33) by another name, and `declare_row` (+21) is `read_matching` (45) inlined.
- **Not of these steps.** `put` runs 75 more in an open than at 12b609b2c825: the row `lay_keys`
  lays out since 1402835f16b, twice at about 37. Main at 4b5e47a87400 runs the same.
- **Left.** An open's copy of its config, 101 instructions, which the input handed by its place
  (below, replacement ST-8) takes off. The 87 of `PathTasks::of`'s closure are this step's.

#### 3.10.1 What a take asks its sink (RL-18)

Read at 3829e14bbf6 by functions, a message handed to a subscriber costs 114 instructions more
than at 4b5e47a87400, whatever its length. None is a table's: they came with the two items this
branch was joined with.

| place | more | from | paid back |
|---|---:|---|---|
| `take_input`'s closure | 33 | ea8f31851c8, 501a896e1ca | this step |
| `reads_stop_for_room`, called twice | 4 | ea8f31851c8 | this step |
| `take_held` | 5 | 501a896e1ca | no: it answers how many units it took |
| `seat_wait`, twice a message | 42 | the kept wait (rxs-W3) | the receive's lane, IDLE-1 |
| `pump`, twice a message | 32 | the kept wait (rxs-W3) | the receive's lane, IDLE-1 |

A take read on from a unit only where it had called nothing of the program, so one that handed a
message out asked nothing further. Since ea8f31851c8 it reads on from every unit, and asked its
sink after each whether it does (`EventSink::reads_on`): whether the link owes answers, whether
its read stops for room, whether the session closed. Most takes find one unit, and for those the
answer is thrown away, as the link has no more.

So the take tells its link to read on while its bound allows, and asks the sink where a unit
behind the first is lent. One the sink does not read on to is kept by the link
(`AfterUnit::Keep`), as the link kept it unread before. Nothing runs between the two
places the question was asked, so its answer is the same.

Measured from 3829e14bbf6 to 68f59a231db: 19 instructions fewer a message, `take_input` 15 and
`reads_stop_for_room` 4. The other 18 of `take_input`'s closure stay: the count of units and its bound.

#### 3.10.2 An endpoint with no config (RL-19)

The same measure has an open's call no shorter: session 2 +273 instructions, session 1 +10, the link
of session 1 +479. By function, in session 2:

| new | | gone | | together |
|---|---:|---|---:|---:|
| `read_span` | +803 | `rows_of` | -783 | +20 |
| `write_verdicts_at` | +456 | `publish_verdicts_at` | -510 | -54 |
| `state_input` | +448 | `place_session` | -500 | -52 |
| `with_endpoint_config` | +404 | | | +404 |

Read in the source, no pair is one work done twice: `rows_of` is deleted and its loop is in
`read_span` (8dadd0b840c), the verdicts' compare is at its callers (RL-17), and the input's stage was
cut out of `place_session` (f7e9f181187). What is left is `with_endpoint_config`. Read
by RL-10's lane, whose body it is, most of the 404 is work counted under other names before, those of
`read_link_words` and `rows_of`; an estimate, not a measure.

Both readers run for an endpoint that states no config, which has nothing to read: `read_span`
looked for the four keys that have a row among words that hold none. It ends at an empty span. Not
measured yet.

#### 3.10.3 The doors of an open that take a value

The doors of an open that take or answer a large value by value. The doors are read in the source
with the input handed by its place (`ValueWritten`, replacement ST-8); the bytes are the lengths
of the copies in the machine code at 2420b5cb13e, before that form, but where the row says
otherwise. A copy the compiler makes in registers has no length there, so a door with none may
still move its value.

| door | value | B | on an open of the pico ABI |
|---|---|---:|---|
| `Session::assemble` | `OpenInput`, its config 672 | 672 | no: that open calls `assemble_at`, which takes the input's place |
| `Session::engine_of` | `EngineParts` | 216 (the table of `open-in-place.md`) | yes |
| `assemble_at`, `assemble_unpublished` | `OpenKeyIds`, `OpenStorage` | 32 each (the same note) | yes, one frame: `assemble_at` is inlined |
| `open_listener_on`, answered; `keep_listener`, taken | the stack's listener, into `PortRow` | 327, row 336 | yes, a listening session: five copies in `listen_row`'s body, three run |
| the program's link row, made and put in its table (`open_row`) | the row | 344 | yes, a link of the program's transport |
| `LinkStatements::of_node`, answered | `LinkSettings` | 176 | yes: 10 copies, 120 instructions |
| `lend_session`, answered | `Lent` with `OpenPlaces` and `LentBeside` | not read | yes; no copy of 128 B or more in its caller but the config's |

So past the config, no door takes a value of its size. The largest left are the listener and the
program's link row, each made on the stack and moved into a row that is already there, and
`of_node`, which every reading of a link's settings pays. `apply_document` copies the config's
statements (624 B) and writes them back; that is the config's door, before the open.

### 3.11 The C the library hides, and the statics that start at zero (RL-26, RL-27)

Read on the shared library at `da8726c649a`: neither is a trait's table, and both are bytes the file
carries as written data.

- **RL-26.** The C of the TLS channel and of Mbed TLS was compiled with its functions visible, so the
  library held an entry of its offset table for each of the fifteen `wz_tls_*` functions its own Rust
  calls: 120 B of `.got`, written by the loader. They are compiled hidden on a Unix
  (`c_hides_its_symbols`), and the calls are direct.
- **RL-27.** A static that does not start at zero lies in `.data`; one that does lies in `.bss`, and the
  file carries none of it.

| static | B | why it was not zero | now |
|---|---:|---|---|
| the TLS arena, its made roots and its open identities | 96 | a tag the compiler chose, and an empty `Vec`, which names an address | the tag is `repr(u8)` with the empty state first; a table is absent until its first entry |
| the process's runtime limits | 96 | the build's rows | the rows a statement left, none while the build's stand |

RAM is what it was: the same bytes lie in `.bss`.

**Deleted.** The process's copy of the build's rows.

## 4. What does not change

The C ABI's surface and every door's answers; the static images' tables except as each step
removes one; the TLS library's own tables; core's `RawWakerVTable`s (`FD_WAKER`), which `core::task::Waker` requires as a static
table; the compiler's panic `Location`s.

## 5. Order and verdict

Steps land as they are ready, each with its tests green, its measured deltas in its register row,
and the old path deleted in the step that adds the new one. Order: RL-1, RL-2, RL-9, RL-3 (steps 1
and 2), RL-6 step 3, RL-4, RL-5, RL-6, RL-8, RL-3 step 3; RL-7 when the generator moves. The
coordinator measures the shared library's sections at each tip. The replacement is judged when
finished: `.data.rel.ro` and `.rela.dyn` of wz's own share at zenoh-pico's level, static RAM not
grown at any step, no table form kept beside its replacement, a hold of a socket type its place
does not name not compiling (3.3.3), and no allocation of the pool after the open (3.8.3).

### 5.1 What the steps left delete, before they start

Read on the shared library of `pico-api-coop-nostd` (`d9c30d7c65`): a table is `.data.rel.ro`
there, with a 24 B relocation for each function address it holds, and `.rodata` with no relocation
in the static images (`nostd`, `pdef`, `api`); the DLL (`ship`) holds it in `.rdata` with a
base relocation of 2 B for each address. A static image links the tables of the types it uses, so
its share is at most the column. The new form adds no table: a thin callee is two words, as the
`&dyn` it replaces is, and its one function is the body the table's method entry pointed to, so the
estimate counts no new text. Each step's tip is measured (`size-verdict`) and its deltas go to its
row; a step whose images grow past what this table names is read again before it lands.

| step | bodies deleted | tables | table B | addresses | estimate per image |
|---|---|---:|---:|---:|---|
| RL-2 | `trait WireWrite`, its blanket implementation over closures, `impl dyn WireWrite` (`write_body`), the 7 `impl WireWrite for` blocks, every `&dyn WireWrite` parameter (49) | 7 | 224 | 7 to 14 | static -224 at most; shared library -224 and -168 to -336 of `.rela.dyn`; ship -224 and -14 to -28 |
| RL-9 | every borrowed `&mut dyn FnMut(..)` and `&dyn Fn(..)` of a signature with a table in any image (3.2.2), in every crate, with each table's `call_once` copy of its closure's body | 13 | 576 | up to 39 | static -576 at most, more where a `call_once` copy is linked; shared library -576 and up to -936 of `.rela.dyn`; ship -576 and up to -78 |
| RL-8 | the `dyn` places of the 14 traits of 3.6.1 and each trait whose one implementor is its only one | 14 | 784 | up to 62 | static -784 at most; shared library -784 and up to -1,488 of `.rela.dyn`; ship -784 and up to -124 |
| total | | 34 | 1,584 | up to 115 | static -1,584 at most; shared library -1,584 and up to -2,760 of `.rela.dyn` |

"Addresses" counts a table's function entries: the method or methods and, for a type with drop
glue, its drop; size and alignment are plain words. No step moves static RAM.

### 5.2 Every table left, by trait (reading of 2026-12-22)

Read on the Linux build of the package library at core `48e09d74af3` (the coordinator's reading,
by symbol and relocation): `.data.rel.ro` 13,408 B, of which 3,792 B are 88 vtables and 1,696 B
59 tables of function addresses; the DLL's 8,064 B against zenoh-pico's 1,168 B holds the same
tables, some of them in `.rdata` (5.1). The reading predates RL-2, RL-9 and RL-8's first steps.
Each dynamic call becomes a static one: a trait with one implementor in a build is named by a type
parameter its composer already holds; one with a closed set of two or three in a build is an enum
of them, matched; a borrowed closure is a thin callback (3.2.2). A table that an outside API
requires stays, named.

| table (vtables, methods) | B | implementors in the build | form | step |
|---|---:|---|---|---|
| `WireWrite` (6) | 192 | 6 writers | thin call (3.2.1) | RL-2, landed |
| closure tables of the signatures of 3.2.2 | ~400 | one closure each | thin callback | RL-9, landed |
| `QueryFace`, `GroupPush`, `MemberReplies` | 168 | 1 each | the type; thin callback | RL-8 1-2, branch |
| `FaceSets` and `FaceNodes` on `FaceTable` | 128 | 1 | type parameter | RL-8 |
| `LinkAdmission` and the registry's reads, on `LinkRegistry` | ~120 | 1 (tests' 2 apart) | type parameter | RL-8 |
| `PooledSession` on `EngineHold` | 88 | 1 | type parameter; the process pool's static named by the crate that names the session type | RL-8, with RL-6 |
| `ReadySet` on the platform's set | 72 | 1 a platform | type parameter of the runtime | RL-8 |
| `HelloRecord`, tls `Transport`, `LinkQueueMemory`, `DrawsEntropy`, `SendClock` | 192 | 1 each | type parameter | RL-8 |
| `InterestAnswer` (2) | 144 | 2 | enum of the two, one walk | RL-8 |
| `ArenaMemory` (2) | 112 | 2: host pages, the program's | enum | RL-8 |
| `CrcFields` (2), `KeyexprOut` (2) | 208 | 2 each | enum | RL-8 |
| `Pieces` of the e2e doors' errors (6) | 192 | 6 error types | one error enum of the doors | RL-8 |
| `StepClock`, `OtherSets`, `SendTo`, `ReplyOut`, `PieceOut` | 312 | 2 to 7 | read again under this rule (3.6.1 kept them by the text rule) | RL-8 |
| closures left (`reached`, `lend_push`, `receive_lent`, `step_link_answer`, `tell_miss`, `declarations_of_record`, `send_keep_alive`, `refuse_unplaced`, `declares_at`, close's `call_mut`) | ~400 | 1 each | thin callback | RL-9 |
| pools' drops (`row_pool::drop_value`, `drop_as`, `bounded::drop_row`) | ~90 | 1 a pool's type | the pool generic over its row | RL-5 |
| a capi-pico door trait over `Debug` (`note`, `settle`, `by_member`, `tell_reason`), `core` `place` (400 B type) | 96 | read in the step | as read | RL-8 |
| `erased_socket` tables (6 of 104 B, 4 of 72 B, drops) and the scout port's | ~1,250 | 2 to 6 a place | match of the place's types (3.3) | RL-3 1 (3.3.1), branch; the scout port's, step 2 |
| `placed_channel`'s free of a marshalled value (3) | 144 | 3 kinds | match on the kind | RL-5 |
| code generator's `ErasedSink`, `write_walked` | 72 | 1 | asked of the generator | RL-7 |
| waker tables (`RawWakerVTable`: engine reader, input, parked wait, `alloc` `Wake`, no-op) | ~160 | 5 waker kinds | one waker kind of the engine; `core::task` needs one table | kept: 32 |
| `core::fmt::Write` of the writers `write!` is used on (`String` 3, `core`, capi-pico 4, `HeapText`, `eq_str`) | ~430 | 10 | a writer that `PieceOut` serves writes without `core::fmt`; `core::fmt` takes `&mut dyn Write` | kept: what `core::fmt` needs |
| `log::Log` (2) | 88 | 2 | the log sink as one function of the C ABI's callback | RL-8 |
| `std::thread` spawn (2) | 64 | 2 | kept: `std`'s | kept: 64 |

Mixed records and named statics, same reading: the config document's members (2,128 B, 3.4.1,
RL-4 step 1, branch), `PROFILES` (416 B), the `&str` tables (1,200 B, 33) and `whatami` names
(128 B) are offsets into one text (3.4, RL-4). The TLS library's OID tables (824 B) are C's, kept.

Target on the DLL: wz's own `.data.rel.ro` to the tables an outside API requires, about 600 B
(`core::fmt` writers, one waker table, `std`'s spawn), the rest of the 8,064 B gone; with the
TLS library's share, at or under zenoh-pico's 1,168 B. `.bss` (1,944 B on the reading, 1,064 of it
`owners::PROCESS`) moves with RL-6; RELRO pages a process keeps private (about 12 KiB of its RSS
on the reading) go with the tables.

Deleted, by step: every trait object named in the table above but those kept, with its `dyn`
places; every closure table of the rows marked RL-9; `SocketOps` and its forwarders, `Dropper`
(RL-3); the pools' drop functions held by address (RL-5); each `&str` and record table of RL-4.

Order: RL-4 step 1 (branch); RL-3, the largest; RL-8's type parameters, then its enums; RL-9's
closures left; RL-4's `&str` tables and `PROFILES`; RL-5's pools and the marshalled free; the
waker kinds and the log sink; RL-7 when the generator moves. Each step lands as it is ready, its
images measured at its tip and its row written.

## 6. Tests

- RL-1: every constant's door reads its id with no schema through `encoding_view`, an owned
  encoding of a constant holds the mark and is never let go to a pool, a pooled encoding's handle is
  never read as a mark, a dropped encoding keeps its constant, the table holds no address (its words
  are the marks), and a schema set on a constant moves it into the pool.
- RL-3 step 1: `a_socket_of_a_type_its_place_does_not_hold_is_refused_and_dropped` (no holder,
  the socket dropped once, no panic, in a place of one type and in a composed one),
  `a_link_over_a_stream_its_place_does_not_hold_is_refused_as_unsupported` (the open answers
  `Unsupported`; the CONTROL, a place that names it, opens), and each composer's test of 3.3.1.
- RL-2 and later: named with each step.

## 7. The constants of the package library (.rodata)

### 7.1 What is measured

The package's common library: the 123 rows of the zenoh-pico API the package compares, its MT
release profile (99 features on the zenoh-pico defconfig; `config-policy` and `config-document`
on, `config-limits` off), x86_64 Linux, the profile `capi-nostd`, linked with `--gc-sections`
from a version script of the rows' roots, against the reference library linked the same way. At
core fc4d44604c: .rodata 34,543 B against 13,796 (+20,747), .data.rel.ro 7,200 against 1,216
(+5,984; its items are sections 2 and 5.2). Every item was split by the input section of the
link map and attributed by the instruction that points at it.

None of the four verdict images builds `config-policy` or `config-document`: both are off in
`deploy/wz-config.toml` (`upstream_off = ["zenoh-pico"]`) and on only in the host profiles
that carry the extension doors (`host-peer-ext`, `host-peer-ext-admin`, `host-peer-all`). In
the core's pico-form DLL `PolicyStatements::compose_into` is the empty body
(`crates/wz-capi-pico/src/config_policy.rs`), so the tables of 7.3 are not in it. The steps of
7.3 measure +0 in the four images and are read on the package library, as RL-4 step 1 is.

The reference library's column of 7.2 is read from its source and from its library linked by
the same recipe. Its sessions take their settings by number keys, its library reads no document
(its build host turns the application's manifest into C, whose structures the program hands it),
and its .rodata holds no name of a policy or of a document's key: the one text it takes by name
is an endpoint's `key=value` options, 323 B. So the 9,788 B of 7.3 are a feature the package has
and the reference has not; they stay on, and their target is the same feature with smaller
bodies. The reference names at its build and opens by numbers; 7.3 names at the doors and opens
by places, the same direction, and the cell's comparison of like with like is the rest.

### 7.2 What each library has, before its bytes

| Feature | package library | reference library | wz bytes in the cell |
|---|---|---|---|
| policies stated by name (`zext_config_set_policy`, a document's `zext/policies`) | on, by contract | none: number keys only, 0 B of policy names | 4,185 (7.3) |
| limits stated by a document (`zext/limits`, a runtime's document) | on, by contract | none: no document read; capacities are fields of structures its build host generates from a manifest | 5,603 (7.3) |
| endpoint options by `key=value` | on | on | 467 against 323 |
| encoding names | on | on | 860 against 808 |
| error sentences | on | none: result codes only | about 2,000 (7.4) |
| TLS over Mbed TLS | on | on | 5,807 against 6,008 of the same C files |

A feature the reference library has not is written here with its bytes and stays on: the
package's profile turns `CONFIG_WZ_CAP_CONFIG_DOCUMENT` on as part of its contract, so the
cell's work is a smaller body of the same feature, not the feature off.

### 7.3 The policy and limit tables: names at the doors, places in the open (RL-10)

The open of every session composes the config's statements (`compose_into`, then
`policy_document::resolve_layers_into`), so the 123 rows reach 9,788 B of tables, each through
the open:

| Item | Bytes | Reached from the open by |
|---|---|---|
| policy ids and value ids, one text (`POLICY_NAMES`) | 3,037 | refusals that name a policy (`PolicyEntry::id`), the `Stated::Read` arm |
| where each policy's names end (`POLICY_NAME_ENDS`) | 164 | `PolicyEntry::id` |
| `POLICIES`, 82 rows of 8 B | 656 | `write_layer` |
| `HELD_AT`, 82 rows of 4 B | 328 | `PolicyEntry::select` |
| `SESSION_LIMITS`, 74 rows of 32 B | 2,368 | `write_limits` over a `LimitSet` |
| session limit ids, one text | 1,671 | refusals that name a limit (`LimitEntry::id`), `FoundLimit::find` |
| `RUNTIME_LIMITS`, 16 rows of 32 B | 512 | `FoundLimit::find`, the `StatedLimits::Read` arm |
| `CAPACITY_LIMITS`, 54 names | 1,052 | `FoundLimit::find` |

What the code does with them at the open (read at fc4d446):

- The statements a config holds are places already: the doors find each name once and keep
  a `PolicySet` (a byte a policy) and a `LimitSet` (`policy_document.rs`, `PolicySet::state`),
  and `compose_into` hands both as `Stated::Set` and `StatedLimits::Set`. A profile is a set
  too (`Profile::layer`). So no value is read twice and no name is compared at the open.
- The names are linked into the open by two things only. The resolution's `Read` arms, which
  find a statement by its id, are compiled into the one resolution the open calls, though the
  open never hands it a `Read`. And every refusal carries the policy's or the limit's id as
  `&'static str` (`Reason::UnknownValue`, `OutsideDomain`, `BuildBound`, `StatedTwice`,
  `LimitOutsideDomain`, `LimitNotRead`, ...), which `compose_into` drops at once
  (`.map_err(|_| Z_ERR_CONFIG_INVALID_VALUE)`).
- `POLICIES` and `HELD_AT` are two rows of the same policy at the same index. A limit row keeps
  three `usize` (24 B on a 64-bit host) for numbers a `u32` holds, and its id's offset.

The structure:

1. One resolution over sets. The open's resolution takes the layers as sets alone. A layer of
   statements by name (a runtime's document, the zenoh-c ABI, the tests) is turned into a set
   by the one finder of a name, which refuses an unknown id and an id stated twice as it does
   today, and is then resolved by the same resolution. No second resolver: the `Read` arms
   are deleted, and the finder is the doors'.
2. A refusal names its policy or its limit by its place (a `u8` of the table), and the id is
   read where a refusal is written out (`Display` of `Refusal`, the zenoh-c ABI's message, the
   tests). The ids then leave every image that writes no refusal out, the 123 rows among them,
   and stay in the doors, which compare names.
3. One row a policy: `POLICIES` and `HELD_AT` merged, the field being the row's index; four
   values at most (read: 110 policies of two values, 8 of three, 2 of four) fit the domain and
   the codes in a byte each: 8 B a policy, 6 B where the row is packed.
4. A limit row of 16 B: `least`, `most` and `capacity` as `u32`, a build whose number passes
   it failing to compile, the open-ended `most` a flag; the id's offset moves to an array of
   ends beside the text, read only with the id.

| Item | Before | After (estimate) |
|---|---|---|
| policy names and their ends | 3,201 | 0 in the 123 rows |
| limit names (session, runtime, capacity) | 2,723 | 0 in the 123 rows |
| `RUNTIME_LIMITS` | 512 | 0 in the 123 rows (no runtime at a session's open) |
| `POLICIES` and `HELD_AT` | 984 | 656 (492 packed) |
| `SESSION_LIMITS` | 2,368 | 1,184 |
| sum | 9,788 | 1,840 (1,676) |

Deleted bodies: the `Read` arms of `select_each` and `select_limit_each` and
`select_stated_limit`'s search inside the resolution, `HELD_AT` as a table of its own, the
`&'static str` of every `Reason` variant that names a policy or a limit, `LimitRow`'s three
`usize` and its `id_at`/`id_len`. RAM: none moves; a runtime's document is turned into a set
of 16 places on the stack of its door, not of the open.

Tests: a refusal names its policy and its limit by its place, and the id read back is the
declared one; a layer of statements by name resolves to the snapshots the set its finder makes
resolves to, and the finder refuses an unknown id and an id stated twice; every limit row gives
back the domain, the capacity and the word `LimitEntry::of` was handed, and one policy row the
field, the values and the held place its two rows give today.

A name hashed in place of its text (a perfect hash with a fingerprint) would take the ids out
of the doors too, but would admit an unknown name whose fingerprint matches; the doors keep the
text and compare it exactly.

#### 7.3.1 The open call: each value read once, where it is stated (RL-10, steps A to K)

Read on core 98dec28b606, session 2, self instructions: the open call is 70,552 against
zenoh-pico's 41,437 and the reference's 41,269. Bodies that read the configuration are 22,128 of
the 29,115 over zenoh-pico; `from_utf8`'s callers are not split there, so that is an upper
bound. Step 1 is not in that core. The cell covers the program's calls that make the config, the
doors of a document and of a policy among them, so moving a read from the open to a door gains
nothing: only a read made once in place of several does.

What the code does (read at the tip of step 1):

- The doors find each name once and keep places. Then each door composes every layer to judge
  its one statement (`amend` and `judge_document` through `resolve_snapshots`), and the open
  composes them all again (`resolve_open`): with n doors called, n + 1 compositions, each a walk
  of `POLICIES` for each layer and of `SESSION_LIMITS`.
- An endpoint is text to the end. Whether it names a group, whether its link can be opened
  (`endpoint::checked`), its TLS keys, the engine's open source and the dial (`locator_text`) each
  cut it again with `read_endpoint`, and most read its pairs again with `read_link_config`.
- Each key the open asks for walks the config's rows (`entries::Walk::next`).
- A policy's name is found by comparing the table's names in turn (`PolicySet::state`).

Measured again at 6a5fb28f9dd (the call's whole path, by the measuring session): 69,332 against the
reference's 40,616, so 28,716 to go. The parts, with what they call: the document's door 17,582,
`z_open` 40,047 (`read_open` 10,911, `assemble_unpublished` 15,374, `open_links` 9,544, the rest of
`place_session` 4,131), the subscriber and the queryable 9,352, the rest 2,351. The list below
goes past the configuration's reading, and is in the order its steps are made. "Now" is measured,
"saves" estimated.

| Order | Step | What goes | Now | Saves |
|---|---|---|---:|---:|
| 1 | C | an endpoint is read 13 times, its pairs with it: the open cuts and judges it once and hands on the view and the pairs. Deleted: the later `read_endpoint` and `read_link_config` calls | 4,890 | 4,500 |
| 1 | E | the address given to the program's transport is read to an `IpLocator` and written back to text (`EndpointText::write` under `begin_at`): the transport is handed the config's own text | 2,802 | 2,800 |
| 2 | F | one `memset` of 3,304 B in `engine_of`, at every open | 3,321 | 3,250 |
| 3 | A1 | a document's string read a character at a time (`walk_string_body`, 46 `write_str`, 92 `from_utf8`): the text is checked once at its door, and a run with no escape is one slice | 4,564 | 4,060 |
| 4 | B | `compose_snapshots` in `read_open`: the open copies the config's snapshot | 3,106 | 2,950 |
| 4 | A3 | `judge_document` composing every layer: a door judges its own statements | 3,215 | 2,900 |
| 5 | A2 | a policy's name compared with the table's in turn (106 `PolicyEntry::id`, `PolicySet::state`, `holds`): found by halving a sorted table | 4,300 | 4,100 |
| 6 | D | the walk of the config's rows for each key: one walk fills `OpenConfig` | 2,054 | 1,700 |
| 7 | G | the plan put a row at a time (53 `ArenaPlan::put`), then laid out: one fold over the rows | 2,113 | 1,450 |
| 8 | H | `tls_config::resolve` for a session with no TLS endpoint: the endpoints' kinds first | 960 | 900 |
| 9 | I | `pico_uuid_wire`: a nibble table | 954 | 500 |
| 10 | J | `getenv` for the clock's delta at each open: read where the first stamp is made | 654 | 600 |
| 11 | K | `tell_groups_declared`, 6 calls in a session that joins no group | 1,147 | 1,100 |
| | | sum | | 30,810 |

C and E are made in one change (RL-10ce): `ReadEndpoints` cuts and judges each endpoint once and
every reader of the open takes its rows. Measured at 783cb3c1e25: the call of session 2 is 60,701
and of session 1 59,549, so 7,316 and 9,091 less than RL-10's step 1, against the 7,300 estimated.
The one-session stack grew by 392 B with them and is over the reference; that is paid back before F.

D, H, I and K are made in one change (RL-10dhik), each work left out and none moved. A key's row is
found by one search, which its read, its walk and its insert take, and the walk of a key the config
does not hold ends there: that is D without a filled structure, as nine keys of an open are left
once H is made. H asks once whether the config states any of the twelve TLS keys and reads none of
them where it does not. The endpoints' kinds are not asked: a node learnt after the open can be
dialled over `tls/` with the session's material, and a file the config names and the open cannot
read refuses the open as before. I reads the id a byte at a time. K looks for a group before the
declared row is read.

The end is 38,500 (estimate), 5 % under the reference, which is less than these estimates can
promise. So each step is measured at its tip, the call of both sessions and the images, and a step
that saves less than its line stops the list until the table is corrected. Step 1 of RL-10 was not
in the measured core and takes part of B and A3 ahead of them. Complete at 40,000 or less, with no
second reader of an endpoint's text left. Steps are RL-10's by these letters; step 2 is 7.3's (the
names out of the refusals, the narrow rows): bytes, no instructions.

B and A3 are one structure, the composed snapshot in the config. A config keeps the policies and
the limits its layers compose, and beside each the layer it came from, in place of the document's
set, the caller's set and the document's limits. A door judges the statements it is handed, each
once, and writes those no higher layer holds; a second document or profile first gives back what
the layer it replaces had written. Deleted: `resolve_placed_into`, `PlacedLayers`,
`write_policy_set`, `write_limit_set`, `write_placed_limits`, the `resolve_snapshots` of `amend`
and of `judge_document`, `compose_into`'s resolution. The tables then leave the open, and the 123
rows with it: the 1,840 B of 7.3 go too. A refusal keeps its code and its door. To settle before
its code: a config must not grow by it.

F is proved before its code, not assumed. The room is said to be judged by each row's own mark;
the step lists every place that reads the room and shows for each that the mark is written before
the row is read, a drop, a close of an open that failed and an unwind among them. A reader that has
no such mark keeps its fill. No byte is read that was not written.

Tests: a statement of a lower layer leaves a higher one's value; a second document gives back
what the first stated and no more; a refused door leaves the snapshot as it was; every order of
the doors ends in the snapshot `resolve_layers_under` resolves, which stays the tests' oracle.

#### 7.3.2 The document's text and the keys, read in fewer steps (RL-21)

The document is read when it is handed to its door, once, into the build's own ids, and `z_open`
reads no text of it. Its cost stands in the open call because a program states its config there. So
what is left is the reading itself (instructions of session 2 at `d2cae01c119`, single-threaded):

| what | now | why it is more than the text asks |
|---|---:|---|
| `LimitEntry::id`, 134 calls | 1,541 | an id is cut out of the names for each row before it is compared; the row holds its length |
| `Walk::read_node` | 1,523 | the same for the members of an object |
| `Lexer::member_name` | 1,373 | the cursor written and held to its end at each letter |
| `skip_trivia`, 60 calls | 620 | called between two tokens that touch |
| `pico_uuid_wire` | 577 | a digit at a time, and a step of an iterator for each |
| `open_persistence` | 344 | four keys that follow one another, a walk of the rows each |

Each keeps its body and its refusals: the length is asked first, the letters are looked through
where they lie, a gap is stepped over where one begins, eight digits are read together and written
back to be compared, and one walk tells whether any of the four keys is stated, as most configs
state none. A walk that filled all four at once was 283 B of code and is not taken.

Not a step here: a program that states its policies and limits by typed doors, and hands no text.
The policy's door is there (`zext_config_set_policy`), a limit's is not. **That makes no part of the
library faster; it changes the call that is measured**, and it adds a public door, so it is the
owner's decision and no number of this table counts on it.

#### 7.3.3 Where a name becomes a number, and what the open reads (RL-22)

A name becomes a number in the calls that write a config, and in no other. There are two forms of
them: `zext_config_set_policy` and `zext_config_set_profile` take one name each, and
`zext_config_apply_document` (`zext_config_apply_file`) takes a whole document. A limit has only
the second. After the call no name is kept.

`z_open` reads no name. What it reads of the settings is numbers (the package library at
`673a74dc849`: 81 policies, 74 limits of a session):

| what | bytes | held as |
|---|---:|---|
| the policies stated, two sets | 162 | the place of the value, a byte a policy, one set of the document and one of the doors |
| which limits are stated, and which without bound | 32 | a bit a limit, in words |
| the value of each limit stated | 8 each | a word, read where its bit is set |
| the profiles named, by the document and by the door | 16 | the place of a row of the build |

The values of zenoh-pico's own keys (the identifier, the locators, the mode) are text, as its
config holds them, and are read under their number.

So the instructions of a document are its door's. They stand in the cell of the open call because
the cell runs from the handing over of the settings to the session, on both sides. Of the 9,511 of
session 2 at `673a74dc849`, single-threaded, by what they are for:

| share | now | step |
|---|---:|---|
| a name to its number: the members, the limit, the policy, the value | about 3,400 | RL-21 the first three; RL-22 the value (344) |
| the letters: names, gaps, strings, numbers | about 3,200 | RL-21 the names and the gaps |
| the walk of the objects | about 700 | RL-21 in part |
| the check, composed as the open composes it (`judge_document`) | 717 | none: kept once for both it would lie in the config, and RAM would grow |
| the write of the keys (`write_document`) | 472 | RL-22: a document that states no key ends before it |
| the copies of the rows | about 490 | the document read in its place (RL-10) |

About 3,500 is left by this count, which is an estimate; the count of each step is written in its
round. Under it only a limit stated by a typed door goes, which 7.3.2 leaves to the owner.

The value of a policy is searched in one body, `ValueNames::place_of`: it compares each id as it
reads it, where the body it replaces looked for the end of the id first and then compared it.

Read after RL-21 (`d52f9fdf917`): the document is 8,189, less by 1,322. Two of its rows grew, and
RL-22 takes both back. `Lexer::member_name` went from 1,373 to 1,499: 21 instructions a letter, a
test for each range of letters made into moves; a letter is one look-up in a set of 32 bytes.
`compose_snapshots` went from 842 to 964: the policies short of a word were gathered into one, a
loop whose counts every word before it kept; they are walked by bytes after the words.

#### 7.3.4 One search of each table by an id (RL-23)

The largest body left in the document's reading is `Walk::read_node`, 2,006 at `d52f9fdf917`. About
1,000 of it finds the one limit the document states: 67 rows passed over, 15 instructions each.
About 400 finds its policy. The search was written out at each of eight readers, and it is one body
for the policies' table and one for a limits' table.

| form of the limits' search | rows read, mean and most of 77 | table, bytes |
|---|---:|---:|
| the rows in their order, the length asked first | 39 and 77 | 0 |
| an order of the ids made when the build is compiled, halved | 5.4 and 7 | 77 |
| a place reckoned from an id's length and three of its letters | 1.8 and 28 | 128 |

The rows are of the build with every capability. The second is taken for the limits of a session:
the third reads fewer rows on the mean but many for some ids, and its table is larger. The order is
the shorter id first, so an id's bytes are read only where its length is the one asked for, 2.2 times
on the mean. Each place of it is that of the least id past the one before, reckoned by the compiler:
no order is made at run time, and a build whose table bears one id twice does not compile.

The runtime's limits keep the first form, being 16. Counted, a document takes 6,528 instructions
before this step, 6,056 with the first form and 5,726 with the second.

#### 7.3.5 A document's text walked once (RL-24)

At `b5880a8eb4e` the reading of a document of six members takes 5,726. Its walk of the text, a
member's name and the `:` after it, the strings, the numbers and the blanks, is 2,300 of them, and
the search of the one policy it states 445.

| body | instructions there | what it does more than once |
|---|---:|---|
| `Lexer::member_name` | 768 | cuts the text twice at the place it is at, checks four ends |
| `json5_rows::next_member` | 565 | a frame and a copy of the name beside `member_name`'s own |
| `Lexer::walk_string_body` | 352 | a walk made for escapes, for two strings with none |
| `Lexer::skip_trivia` | 248 | a look at the place and the end for each blank |
| `Lexer::number` | 153 | the place moved for each digit |
| `PolicyEntry::place_in` | 445 | the rows of 81 policies in their order |

The lexer holds the text it has still to read, not the whole and a place in it: the next byte is the
first of what it holds, and its place is reckoned where a refusal names one. A member is read by one
body, `Lexer::next_member`, that the tree's builder, the skip of a value and every reader of rows
ask for; each spelled the steps out. A string with no escape is one scan to its quote. A policy is
found as a limit of a session is, by an order of the ids made at build: 6.0 rows on the mean and 7
at most of 122, where 61.5 and 122 were read. One body makes the order of both tables and one walk
halves it.

#### 7.3.6 What a walk does beside the text (OD-1)

At `7b92df0fe0d` the door of a document of two statements takes 5,414 in the second session's
prepare, `DocumentRows::read` 4,338 of them (M). The names are 47 bytes and the two strings
the rest of the text, so most of it is not the reading of a byte:

| body | instructions there (M) | what it does beside the text |
|---|---:|---|
| `Lexer::next_member` | 1,265 | past its names, cuts the text as a `str` for each byte it moves by, and tests where a character ends |
| `Lexer::skip_trivia` | 366 | a call for each blank, nine of which are one space |
| `ValueNames::place_of` | 387 | passes the names before the one it finds a byte at a time |
| `LimitSet::stated` | 374 | two iterators flattened into one, for one limit |
| `compose_snapshots` | 716 | reads the whole of each set of policies, and the door's own set states none |

A byte the walk has matched is taken as the character it is, which leaves no end of one to test, and
a blank is passed over where it is met: the call is made for a comment. A set of policies keeps the
place past the last it states, which ends a walk of it and makes one that states nothing no walk at
all. The names of a policy's values are passed over a word at a time. A limit's walk is one loop
over the words. The expected gain is 1,200 of the second session's open call (E), which loses by 114
(M) where the open returns before its links.

#### 7.3.7 A stated policy judged alone, in place (OD-2)

At `64b3542ba49` `zext_config_set_policy` takes 1,525 in each session's prepare, 1,529 in the build
of several threads (M), to write one byte. It copied what the config states of its policies, stated
the one in the copy, composed the whole of the copy as the open does and moved it back:

| what the call held | instructions there (M) | after |
|---|---:|---|
| `ValueNames::place_of` | 277 | stays: the value's name found |
| `compose_snapshots` | 273 | goes |
| the check of UTF-8 | 225 | goes: bytes are compared with bytes |
| copies | 202 | go |
| the statements of the document cloned | 183 | goes |
| `PolicyEntry::place_by` | 172 | stays: the policy's name found |

The composition selects each policy by that policy's row alone: whether a stage after the build
decides it, and whether the build's domain has the value. No statement changes what is said of
another, and every door keeps what composes, so the composition said again what the last door had
said of all the rest. `PolicySet::admit` asks the two questions of the one row before it writes, so
a refusal has nothing to put back and the config stays as it was byte for byte.

A profile states limits as well, which the key ids of a document are counted against, so
`zext_config_set_profile` still composes, until 7.3.8; it does so where the statements lie, and
puts back the profile that was named, one word.

One answer moves: a policy that is no UTF-8 beside a null value is `Z_ERR_NULL`, where the policy
was judged first and answered `Z_ERR_CONFIG_INVALID_VALUE`. The expected gain is 880 of the call (E),
in the prepare of every session.

#### 7.3.8 A document judged as it is read, a profile when it is built (OD-3)

At `759a5e3106c` a session's prepare under a profile whose document states a dictionary spends
3,307 in `compose_snapshots`, in three calls (M): the profile's door, the document's and the open.
In the plain cell the document's door alone composes, 331 (M). The composition writes both
snapshots whole, and a door reads one answer of it: whether anything was refused. What it can
still refuse, once each statement was judged by its own row, is two things.

| what a door asked the composition | who answers now |
|---|---|
| is each policy and each limit of the text one the open selects | the reader, by the row it found the name in: `PolicySet::admit_once`, `LimitSet::admit` |
| does the build have each value the profile states, and only a session's limits | the build: `Profile::composes`, a constant of the profile's row |
| are the document's key ids within `MAX_SHARED_KEY_IDS` | `PlacedLayers::max_shared_key_ids`: that limit of the document, else of the profile, else the base's |

- The first document a config is handed is read where the config holds it, and a refusal empties
  the rows. What the config held was taken out of it and put back, and there is nothing to take
  out before the first. A second document still sets the first aside, in a frame of its own.
- The bodies that go: `resolve_snapshots` in the two doors, `DocumentRows::check_key_ids` with its
  second judgement at the open, `PolicySet::state_once`, and `LimitSet::state` from every image.

One answer moves: a document with two faults, a statement the build refuses and a `zext/e2e` of a
shape this form does not take, is `Z_ERR_CONFIG_INVALID_VALUE`, where the second was judged first
and answered `ZEXT_ERR_UNSUPPORTED`. The expected gain is about 640 of the document's 3,245 in the
plain cell and 2,200 under a profile (E). What is left of the composition is the open's.

#### 7.3.9 A document's words read whole, its keys kept as text (OD-4)

At `fa15374d30a` the reader of a document takes 2,375 of a session's prepare in the plain cell, and
under a profile whose document states a dictionary the first session's prepare spends 17,155 in
four bodies of the lexer (M, the second at `98fd073e542`). A name was read a letter at a time, and
an id sought by halving a table of every length.

| body | plain cell (M) | profile, first session (M) | after |
|---|---:|---:|---|
| `Lexer::next_member`, `Lexer::string` | 961 | 13,984 | the end of a run is asked a word at a time (`run_len`) |
| `Lexer::number`, `number_as_u64` | 228 | 3,171 | a number of decimal digits alone is read in one pass (`Lexer::digits`) |
| `LimitEntry::place_by`, `PolicyEntry::place_by` | 366 | | only ids as long as the one asked for are compared (`IdOrder`) |
| `ValueNames::place_of_bytes` | 277 | | a name that differs is passed from where it differs, not read again |
| `Walk::read_members`, `Walk::read_node` | 761 | | a member found hands what its reader does with it, not the row copied |

- The grammar and the refusals stay. A number with a sign, a fraction, an exponent or an `x`, and
  one past a `u64`, is read as before, by the text.
- `DocumentKeys` kept each key's value for all three modes and a lexer for each list. The frame of
  `apply_document` was 2,208 B before and is after (M): the rows of keys and of listener entries
  are what fills it, still to be made smaller. It keeps the text of each value, checked as the
  document is read, and the value is read again where the key is written, when the mode is known. A
  document that states keys pays that second reading; the cells' documents state none.
- The bodies that go: `BARE_NAME` and `is_in_bare_name`, `Lists` with `lists_below`, and the ids'
  length compared at each step of a search.

The expected gain is about 1,400 of the plain cell's prepare in one thread, 240 in several, and
9,000 of the first session's under the profile (E). Each is the bodies' count times 0.78, the part
of the last step's count that was measured.

#### 7.3.10 A config's policies composed as they are stated (OD-5), its reading under no frame of the assembly (OD-6)

An open composed its config's layers each time: `compose_snapshots` is 331 of the plain cell's
prepare in one thread and 1,102 to 1,605 under a profile (M), and the doors had judged every one of
those statements before.

- The config holds the snapshot its doors composed (`StatedPolicies`): the policies, and two sets of
  bits that say which of them the document and the doors stated. A door writes its value at the
  policy's place; the open reads the snapshot where it lies.
- Each profile's snapshot, and a config's that states nothing, is a row made when the build is
  compiled (`Profile::each_over`), and a profile's limits are written by their places.
- The order of the layers stays: the build, the profile, the document, the doors. A profile named
  after a policy was stated is composed again under what the bits say was stated.
- No door keeps a statement the build refuses, so no open refuses one. The open's own answer for
  such a statement had no config that reached it, and goes with its tests.
- What the config holds of its policies is 86 B where two sets of 74 B were (E).

| body that goes | what did its work |
|---|---|
| `compose_snapshots`, `resolve_placed_into`, `PlacedLayers` | the snapshot the config holds |
| `PolicySet::admit`, `admit_once`, `admit_at` | `StatedPolicies::admit`, `admit_of_document` |
| `write_policy_set`, `write_limit_set`, `write_placed_limits` | `PolicyEntry::carry`, `LimitSet::write_over`, `Profile::write_limits` |

The expected gain is about 330 of the plain cell's prepare and 1,250 under a profile (E).

The open's deepest stack at `2505b20893b` is 3,904 B (M), 240 over that at `fa15374d30a`: `place_in`
grew from 928 to 1,328 when the assembly's two steps came into its frame, and it stood under
`read_open_in`, 1,504. The first step now reads the config and then calls the assembly
(`assemble_read`), so neither frame stands under the other. What the reading answers lies in the
session's block already, so nothing is copied for it. At `65c63f53d6f` the reading's path is
2,976 B and the assembly's 3,176, the deepest (M): `assemble_read` is 1,344 of it, under which
three calls are about as deep as each other, the build's 1,056, the prepare's 832 and
`state_input`'s 736. The two steps take 607 off the second session's prepare in the plain cell and
1,746 under the profile (M).

#### 7.3.11 The steps the open's cells still need of the config's side (OD-7 to OD-22, OD-25 to OD-27, SF1, SF2a, SF2b, SF5, RP-1)

Estimates of the function table of `65c63f53d6f`, a second session's prepare in one thread, the
plain cell and the profile. A line is a code line of 64 B an open touches, and counts only where
the whole line is gone.

- **OD-7, a document with a dictionary is not read again.** The dictionary of key ids keeps the
  document's text and, past it, what the document states beside its key ids in the build's places:
  its profile, its policies, its limits, its transport and its node's address, 2 to 10 B each. A
  document of the same bytes is known before it is checked as UTF-8 and stated from those rows. The
  block is as wide as it was, and what is kept goes with the dictionary's last holder. One that
  states a key of the config, a link's form, a link set, a group, a gossip key or `zext/e2e` is not
  kept, nor one a door states a policy over. 4,235 instructions of a second session's prepare under
  a profile. A first session pays for the keeping, about 35 code lines.
- **OD-21, a document with no dictionary is known by its config's place.** A config's place goes back
  to its pool with a text room past its values, and the next config takes the place given back last,
  the same one. The document and OD-22's record lie last in the page the config's values end in, or
  in the next where that one is short for them, and one word names their place. So a document that
  finds room beside the values takes no page of its own, and the values still to come have the most
  room before it; constants hold both. Only the config in a slot reads or writes the word for it: it
  is taken out before a value, or a copy's values, reach that far, and when the pools are given up. No
  memory is added but the word. A document past 1,024 B with its record is not kept. The record is written and read back by the one body the dictionary's
  place uses (`kept_text`). 2,070 instructions of the plain cell (E); a build whose cells hand no
  document gains nothing. What is kept is stated, and what is to be kept composed, in frames of
  their own, which a document's reading does not lie over: in its frame they cost 64 B of the
  first session's stack in one thread and 32 B in several (M).
- **OD-22, a document is kept once, where its reading puts it.** OD-7 kept a document in a second
  pass: it searched the text for the list its reader had just read, moved the place of each key, and
  wrote a row for each policy and limit, 1,307 instructions of a first session's prepare under a
  profile (M). The dictionary's place now takes the document whole in place of its list, the keys'
  places counted from the document's start, and past it one copied record of what it states and the
  numbers of the limits stated. The process looks for a dictionary once and names one once. Only a
  dictionary in the pool's place keeps its document: one of the heap would take more memory for it.
  The pool has one place, so while one document is kept, a second, other one is read each time.
  The open judges the key forms by the statements themselves, and asks for group rows only of a
  config that states one. At least 1,250 instructions and 72 lines of LL of a first session, and
  about 500 instructions of a second, are what it owes (E).
- **OD-8, the frame of the document's reader.** The rows of `DocumentKeys` (24 B a key) become a
  place in the table and an offset in the text (8 B), and the listener entries one checked slice
  read again where they are written. `apply_document` 2,208 B to about 320.
- **OD-9, the assembly without what the build prepares.** A policy value's name is compared with
  those of its length only (300), the config's dials are counted once and only where the kind reads
  them, and a config let go drops what it filled (300). What `assemble_read` hands the build is
  written in the session's own place by the build's lane, which counts its 300 and the 336 B of
  frame; the images OD-5 and OD-6 added go with that hand-over, not here.
- **OD-10, a row of a key list read by the shape of the row before.** The names of a row and their
  order are the same in each row: their bytes are compared at once, and a row that differs is read
  as now, so the grammar stays. About 3,000 of a first session's 24 rows. Built with the
  dictionary's rows, by the lane that holds them.
- **OD-11, withdrawn.** The open's values as rows of one table: of the 948 instructions the two
  bodies run, about 40 look a value up. The rest carry answers and refusals, which a table does not
  shorten.
- **OD-12, withdrawn.** A refusal's code behind one cold door is OD-14's: a body no config of the
  session asks for is not entered, so its refusals are not laid beside the open's.
- **OD-13, the plan of a config kept with its place.** The judgement of the policies, the limits,
  the session's kind and its links' layers answers the same for a config that states the same. It is
  parted from the endpoints and the session's id, which differ, and its answer stays in the config's
  place under OD-7's one word. No memory is added. About 110 lines of a second session, some of them
  the build's lane's.
- **OD-14, a statement asked for once.** A config answers once whether it states any table, and the
  open enters the body that admits them only then. `read_open_in` is 89 lines as it is laid, 56
  without what no config of the cells states, and `place_in` 69 and 50.
- **OD-15, an endpoint read in one pass.** Nine bodies walk the text of an endpoint again and again,
  55 lines (M): one pass writes its scheme, its address, its port and where its options lie, about
  20 (E). The old bodies go with their last callers.
- **OD-16, the pools' layout read where it lies.** `Reserved::lay` copied the build's plan, a
  constant, into the head of the region: 24 code lines and 18 data lines of a process's first
  session (M). A table of chunks now keeps its plan's address, and of each class its first free
  chunk and how many are held, 8 B where it kept 24 and the class's number. Zero bytes say that
  every chunk is free, so laying the pools writes where the memory and the plan lie and nothing of a
  kind, and the counts' zeros are the block's own. A program's own counts have their plan copied
  into the region once, as nothing else keeps it. A take reads the plan's line of its class (16 B a
  class) beside the pool's, and a give looks its place up over 8 lines where it was 12; a payload's
  give reads no plan. The C locale is still made with the region: made by the first door that reads
  a number, it would be memory taken after the open.
- **OD-17, an unstated limit is not written.** The numbers of a config's limits are read only under
  the bit that says each was stated, so a config that states none writes the bits alone: 114
  instructions of a prepare, the set zeroed as the config is made and again as its document is read.
- **OD-18, the plan of the build's own policies as a constant** is the build's lane's, counted there.
- **OD-19, the assembly's two halves run one after the other.** The config's half makes the
  engine's input and the links' parts in the open's room and returns; the engine's half prepares
  the session and makes its handle. The open's deepest chain in one thread is 3,144 B (M) with
  `assemble_read`'s 1,328 under `prepare_over`'s 832, and about 2,216 without it (E). Built:
  `state_open` writes what the session is made of in the room (`OpenStated`), and
  `assemble_stated` prepares the engine and makes the handle. `assemble_read` is gone. The room
  is the open's own and lies where the first link's buffer will, so no memory is added.
- **OD-20, one loop over the document's one table.** The table names what each member is read into,
  but eight members open their own object, find their own names and step over their own commas. A
  row of the table says the value's form and its place, and one loop writes it there. The document
  is 240 code lines of a first session's prepare under a profile (M), about 111 so (E). The grammar
  and the refusals stay.
- **SF1, the open asks a config only what it states.** Between a config's endpoints and its
  persistence the open asked some fifteen questions, each a branch past a refusal, of every config.
  One reading answers whether any has something to judge: an endpoint that is not `tcp/`, a
  listener, a role that is not a client's, a group, a set, a catalogue, a key of TLS, a document
  that asks for the program's transport where none is handed, or a policy whose value a question
  reads. A config that states none takes the constant answers, and has the key ids it states
  admitted, so a config under a profile and its dictionary takes that way too. Every other goes
  through the one body that holds the questions, cold, in the order and with the codes they had.
  The two are held to one answer by a test that states each value of each policy in turn. A build
  without the program's transport asks always.
  `read_open_in` runs 45 to 54 lines of a prepare (M), about 33 so (E).
- **SF2a, the open's questions answer in one place.** The answers of the open's reading lay in three
  frames at once: the tables as `TablesAtOpen::admitted` answered them, all of them in
  `read_asked`'s `AskedAtOpen`, and that value again in `read_open_in`, which wrote the reading out
  of it. The reading is now written in the open's room once the zid and the endpoints are read, as
  a config that asks nothing has it, and each question writes its answer there; a question that
  refuses drops it where it lies. The links' statements are judged and copied in a frame of their
  own, none of them judged a second time as it is copied, and a carrier is read without a
  statement, some 200 B, carried to it. The deepest chain of every open in one thread is this one:
  3,320 B of a first and a second session, 3,480 B with a watch or a listed set, 3,464 B of a
  composed one (M, `b735396b24e`), where 2,840 and 3,096 are owed.

  | Frame of the chain | Before (M) | After (E) |
  |---|--:|--:|
  | `open_of`, `place_session`, `place_in` | 832 | 832 |
  | `read_open_in` | 1,056 | about 300 |
  | `read_asked` | 656 | about 300 |
  | `TablesAtOpen::admit` | 880 | about 300 |
  | the deepest question under it | 56 to 200 | the same |

- **SF2b, the engine prepared under no assembly's frame.** The assembly moved all an open states
  into its own frame and prepared the engine beneath it, so the two deepest frames stood at once:
  `prepare_over` 912 and `assemble_stated` 992 (M, `892e2b20e2e`). What the engine is made of now
  lies apart from what the session states, each in the open's room; the engine is prepared in a
  frame that returns before the assembly's stands. The deepest chain of a first session in one
  thread was 3,000 B with a watch and 3,096 of a composed one, and a second session's 3,000 with a
  listed set (M, `eeb0180ee93`); 2,840, 2,936 and 2,840 are left (M, `65297e2cefd`), the new
  frame being 832.
  An open whose endpoints are all tcp, with one listener at most and nothing stated that an open
  judges, asks the gossip of its role and its tables alone, and no longer enters `read_asked`:
  17 lines and 176 instructions (M, `eeb0180ee93`), about 13 and 150 of them saved (E).
- **RP-1, a paced replay's next turn is its face's alone.** The turn's instant lay in the face's row
  and again in the session's ledger, so each paced turn was preceded by a look that found nothing
  and followed by a bookkeeping that had none to do. The face's row now takes its own turn at its
  own instant, and the ledger falls due by the gets alone. A turn that spent its burst moves no
  link's count. About 130 to 300 data lines of a second session that settles (E, not measured).
- **OD-25, no TLS channel that no link takes.** An open over the program's transport made the secure
  channel of the host's links as any open does and let go of it unused. Where every link rides the
  program's transport and the config states no certificate and no key, none is made now, and the
  links' parts say so; material a config does state is judged as before, with the same refusal.
  The channel cost such an open 28 lines (M, `065e639af00`): 9 in `state_open`, 5 in `dial_of`,
  6 dropping it, 3 of data, and 5 in `read_asked`, which SF2b and the step before it may already
  have saved. About 23 are this step's (E, not measured).
- **OD-26, a node's clock is judged once.** An open resolved the clock's bound before it took
  anything, and as it built the clock judged the node's zid and role again and kept a place for a
  refusal it had already answered. The bound resolved now holds the zid, the role's answer and the
  bound, and the clock is written of it; only the counted clock, whose maker cannot fail, still says
  why it holds none. Making the clock at its first use instead would take memory after the open in a
  build whose standing is the node's own, so the clock is still made at the open. Three to five
  lines (E, not measured).
- **OD-27, the room of heard events is left as it lies.** The state of a session is zero as its
  block is taken, and the room's empty events were written over it. An event of zero bytes is an
  empty one now, so nothing is written there before the first. Four lines (E): three of data and one
  of code.
- **SF5, one reader of a row, which lies in one place.** A row of a list was read by two bodies, one
  by the bytes of the row before (OD-10) and one token by token, and a row that differs in its last
  text was read twice. One loop now asks before each value whether the text is the last row's: it
  steps over it by its bytes, or reads from there token by token. The row (168 B) lies once in the
  reader's frame and is lent to its taker, where it lay about five times: `read_more_rows` 1,088 B
  (M) to about 480 (E). The room a name is unescaped into goes from the frames of the walk, which
  nests, to the look-up's: about 140 B over two levels (E). The deepest chain of a first session's
  open in one thread, 3,336 B (M, `9d21e0ae7d4`), is owed below 2,824.

### 7.4 The rest of the cell, by owner

| Item | Bytes | Owner, structure |
|---|---|---|
| policy and limit tables | 9,788 | RL-10, 7.3 |
| Mbed TLS (C) | 5,807 | none: under the reference's 6,008 of the same files |
| jump tables of the compiled machines and passes | 5,328 | none: the reference's are 5,380 |
| `process_pool::Reserved::region`'s constant | 1,064 | another lane: the arena's initializer, copied from .rodata (7.5) |
| `place_session`'s constants | 728 | another lane: the open's initializers, as above |
| `walk_chain_with::<ExtEntryWalk, ...>`'s constants | 1,048 | SCE, one request with every generated share (7.7) |
| `ENCODING_NAMES` | 860 | RL-1 (3.1): the text of the encodings zenoh-pico names |
| endpoint option names (`EndpointText`) | 467 | the locator grammar's, RL-4 (3.4) |
| error sentences of the host stack and `Display` texts | about 2,000 | RL-12: the diagnostics `log-sink` turns on (7.8) |

The cell is complete when the package library's .rodata is at most the reference library's,
read by the same recipe, and each line above has either gone or stands with its reason. Its
.data.rel.ro cell is complete the same way, at most the reference library's 1,216 B, its items
owned by RL-1 to RL-9 (sections 2 and 5.2).

### 7.5 Whether the cells win once every step is done

Read on the split of 7.1's libraries by symbol (2026-12-23, the reference's column corrected
for its Mbed TLS share). An amount marked est. is an estimate; a line whose amount is not read
is marked so, and nothing is counted for it. Each column sums to its section.

.rodata, 34,543 B against 13,796 B (gap 20,747):

| Item | wz | reference | Step | Takes off | Left over the reference |
|---|---:|---:|---|---:|---:|
| policy and limit tables, ids and rows | 9,788 | 0 (number keys, 7.2) | RL-10 (7.3) | -7,948 est. | 1,840 est. |
| runtime limit ids (one text) | 336 | 0 | RL-10: no runtime table at a session's open | -336 est. | 0 |
| error sentences and `Display` texts no row reads (`wz_runtime_posix` 925, unreferenced 850, the rest) | 2,000 est. | 0 (result codes only) | RL-12 (7.6): a refusal held by its place, its text made only where it is read | -2,000 est. | 0 est. |
| initializers copied from .rodata (`Reserved::region` 1,064, `place_session` 728, `ArenaPlan::blank` 104) | 1,896 | 0 | another lane: the arena's (`region`, `blank`) and the open's (`place_session`), asked by the coordinator | -1,500 est. | 396 est. |
| `walk_chain_with`'s constants (generated) | 1,048 | 0 | SCE (7.7): accepted, its landing awaited; first whether the walker's leaving takes it | not read | 1,048 |
| endpoint option names | 467 | 323 | RL-4 (3.4) | 0 | 144 |
| encoding names | 860 | 808 | RL-1 (3.1) | 0 | 52 |
| capi-pico's send statics (`REPLY_SEND`, `PUBLISHER_PUT_SEND`, `PUBLISHER_DELETE_SEND`) | 360 | 0 | RL-5 (3.5) | -360 est. | 0 |
| `core`'s (digits, `from_utf8`, a jump table) | 784 | 0 | RL-13 (7.6): `core::fmt` out of the 123 rows | not read | 784 |
| format pieces | 139 | 0 | RL-13 | not read | 139 |
| other strings (the engine's, the runtimes', the generated code's) | 2,425 | 232 | RL-11 (7.6): read item by item | not read | 2,193 |
| other constants (the session core's and the engine's rows, literal pools) | 2,977 | 1,130 | RL-11 (7.6): read item by item | not read | 1,847 |
| jump tables of wz's machines and passes | 5,212 | 4,836 | none | 0 | 376 |
| alignment | 444 | 459 | follows the rest | 0 | -15 |
| Mbed TLS | 5,807 | 6,008 | none | 0 | -201 |
| sum | 34,543 | 13,796 | | -12,144 est. | 8,603 est. |

7.10 reads this again with every item owned: about 17,343 B, 3,547 over, not 8,603.

So .rodata does not win with the steps of RL-1 to RL-10: about 22,400 B against 13,796. The
8.6 KB left are the lines marked not read, each now a step (7.6): the constants and strings of
the session core, the engine and the runtimes read item by item (about 4 KB over the reference,
the largest share), `core::fmt` out of the 123 rows, and the generated constants in the SCE
request (7.7). The error sentences' line and the initializers' are counted as taken off; the
first is RL-12's to design, the second another lane's.

.data.rel.ro, 7,200 B against 1,216 B (gap 5,984; with .data and the other data sections,
8,752 B against 3,072 B, the rest of which wz has less of):

| Item | wz | reference | Step | Takes off | Left |
|---|---:|---:|---|---:|---:|
| vtables (43) | 2,064 | 0 | RL-8 static dispatch, RL-9 thin callbacks; `log::Log` a C callback (5.2) | -1,904 est. | 160 (`core::fmt`'s `Write`, `Display`) |
| hand-made call tables: `erased_socket` (6 x 240) | 1,440 | 0 | RL-3 (3.3) | -1,440 | 0 |
| hand-made call tables: pools' drops, scout port, the session's, wakers | 448 | 0 | RL-5, RL-3 step 2, RL-9; one waker table kept | -416 est. | 32 |
| `ChainSite`s of the generated codecs (30, two `&str` each) | 960 | 0 | SCE (7.7): a site's number, its names one text and u16 offsets; accepted, its landing awaited | -960 | 0 |
| `ChainSiteRule`s of the generated codecs (29, a site's address each) | 464 | 0 | SCE (7.7): integers alone once the site is a number; accepted, its landing awaited | -464 | 0 |
| pointer structures of wz (`resolve_layers_into`'s layers 128, `Role::named` 120, `read_link_config` 72, `PathTasks::of` 48) | 368 | 0 | RL-10 step 2, RL-4 | -368 est. | 0 |
| capi-pico's entity statics (18 x 24) | 432 | 0 | RL-5 (3.5) | -432 | 0 |
| a `&str` array and format pieces of the engine and the C ABI | 32 | 0 | RL-4 | -32 est. | 0 |
| C tables (Mbed TLS) | 824 | 1,168 | none: under the reference's same files | 0 | 824 |
| alignment | 144 | 48 | none of its own: measured again once the tables are gone | not read | 144 |
| sum | 7,176 | 1,216 | | -6,016 est. | 1,160 est. |

So .data.rel.ro wins, narrowly, when every step lands and SCE's change for the request lands:
about 1,184 B against 1,216 B, estimated. SCE accepted the request (its probe asserts no
relocation); without it the cell would be about 2,600 B and lose.

### 7.6 The steps the cell still needs (RL-11 to RL-13)

- RL-11, the rest read item by item: read (7.9), every item given to its owner, and folded into
  RL-10 and RL-12.
- RL-12, records by event: a diagnostic is an event number and its typed arguments, as RL-10
  step 1 holds a policy's refusal by its place, and its sentence is made outside the image (7.8,
  the owner's ruling of 2026-12-23).
- RL-13, `core::fmt` out of the 123 rows: the callers that pull it in are written down first,
  by the chain of calls to `core::fmt::write`, `<u32 as Display>::fmt` and the format pieces
  in the measured library (read by the measuring session), then each is given a writer that does
  not go through `core::fmt` (`PieceOut`, 5.2). It takes `core`'s digits (784), the pieces
  (139) and the `fmt` vtables (160 of .data.rel.ro).

Mbed TLS opens no step: its .data.rel.ro (824 B) is under the reference's same files (1,112 B).

### 7.7 The generated codecs' share: one request to SCE

Measured at core `fc4d44604c` with SCE `dc6069b8043`; read again with the pin after the
dispatch rework. Three items, one request, accepted by SCE and awaiting its landing:

1. `ChainSite { codec: &'static str, field: &'static str }` (forge runtime `records.rs`), a
   constant for each chain of a generated codec (`*_EXTENSIONS_SITE`): 30 of 32 B in
   .data.rel.ro and 60 relocations. Wanted: a site is a `u16`, its names one generated text of
   `codec\0field\0` with `u16` ends, read only where a hook shows a chain or writes a refusal.
2. `ChainSiteRule` (`chain.rs`), a constant for each chain a view scans (`*_SITE_RULE`): 29
   of 16 B in .data.rel.ro, as its `site: &'static ChainSite` makes the compiler promote the
   constant there, though the type's own comment says no image relocates a rule. With 1, the
   rule is integers alone and lives in the code.
3. The constants `walk_chain_with::<ExtEntryWalk, ..>` reads (952 B and 96 B of .rodata, no
   relocation): first whether they leave the image with the walker under the dispatch rework's
   by-document form, in which case that rework pays them; else which of the set's tables
   (`SCANS`, `ADMIT`, `PLACES`) they are, then their fields' widths and shared rows.

### 7.8 The library's log: records by event, sentences outside the image (RL-12, RL-13)

Owner's ruling, 2026-12-23: shape 1 below, a change of the public log ABI.

What it replaces. The session core's diagnostics (`diag_error!`, `diag_warn!`, `diag_info!`,
`diag_debug!`, `diag.rs`) write a record only with `wz-session-core/log`, which every crate of
the package takes with `default-features = false`; the package library turns it on with
`log-sink` (`wz-capi-pico`). Each record goes through the `log` facade as
`core::fmt::Arguments` (`diag::Sink::write`), and the sink formats it where it is written into
its ring; the door `zext_log_set_callback` then hands the program a `zext_log_record_t` whose
`message` is that NUL-terminated sentence (`log_sink.rs`). So the door pulls in every sentence a
diagnostic writes and `core::fmt` with them: `wz_runtime_posix`'s 142 B and 113 B sentences, for
one, are written only by the warning of a refused join (`host_group.rs`). The state machines'
runtime writes through the same facade under its own target, with `wz-session-core/log` turning
its `log` feature on. The reference library logs nothing at its release level.

The shape:

1. A record is an event: `zext_log_record_t` carries the level, an `event_id` (`u16`), an array
   of typed arguments (a tag and a value each: integers, an address with its port, a short text
   copied into the record, a result code) and the library's build id. The NUL-terminated
   `message` is deleted, with `module` and `truncated`.
2. The catalog of events (number, level, sentence template, argument types) is generated by the
   build from the record sites: each site names its event and its template; a generator collects
   them, refuses a number used twice and a number a retired event held, and writes the catalog
   with the build id. The catalog ships beside the library and is not in its image.
3. One entry, `zext_log_format(record, buf, len)`, makes the sentence outside the library: it
   matches the record's build id with its catalog, and where they differ writes the number and
   the arguments as they are.
4. A number is never given again: a deleted event stays in the catalog marked retired.
5. The old path goes in the same step: the ring keeps no text, no sink formats a record, and the
   `log` facade's `Arguments` leave the record sites.

An event is named by a pair, its provider and its number, as a system's event providers name
theirs: `zext_log_record_t` holds a `provider` beside `event_id`, wz is one provider and the state
machines' runtime (SCE) another, each giving its numbers from one declaration and never again.
Every catalog is one JSON form, headed by its provider's name and the form's version: wz's is
generated in that form, and SCE generates its own from its declaration (its event seam, a
`no_std` sink with no `core::fmt`, which leaves nothing where no sink is set). SCE's record holds no provider: its sink trait is
SCE's alone and names it, so wz's implementation of that sink sends SCE's record as wz's one
`zext_log_record_t` with `provider` set to SCE's (SCE's decision record confirms the shape). One
formatter reads the two catalogs and the names of the machines' states and events, which are
generated outside the image: SCE's catalog points at the code generator's table where one
exists, and a table is generated beside the machine where none does. That bridge is a step of
its own, RL-12b, once the SCE pin has moved to the seam.

The formatter and the catalog are one body (a crate of their own): the tool beside the library
that `zext_log_format` is links it, and so does the zenoh-c preset, which is held to a sentence.
In zenoh-c, `zc_init_log_with_callback(min_severity, callback)` hands the callback each record at
`min_severity` or above with its level and its `message` (zenoh-c 1.10.2,
`src/lib.rs` @ `pub extern "C" fn zc_init_log_with_callback(`), the `message` field of the
tracing event formatted into the record (zenoh 1.10.2, `commons/zenoh-util/src/log.rs` @
`record.message = Some(format!("{value:?}"));`), a sentence; a program reads it
as the reason a declaration was refused, as upstream refuses with a log line only. The preset
(`wz-capi-c`, `log.rs`) is a sink of the same diagnostics (`handed`, over `diag::Sink`), not of
the `zext` door, so after the change its sink formats each event by the linked catalog, compiled
into it as generated constants, and hands the callback the sentence as today. The sentences stay
in that image because its contract asks for them; the pico DLL and the package library carry
numbers and arguments alone, and the cell is read on those two.

Tests of the step: an event's record carries its number and its arguments, and the formatter
gives back the sentence the template states; a catalog of another build id gives the number and
the arguments; the generator refuses a number used twice and a retired number given again; and in
the zenoh-c preset one refused declaration hands `zc_init_log_with_callback`'s callback the
sentence of its reason.

The ABI record the step files with its code (`docs/abi/pending`, `change = "break"`, approved by
the owner, 2026-12-23) says: `zext_log_record_t` holds `event_id`, the typed arguments and the
build id in place of `module`, `message` and `truncated`; `zext_log_format` is new. Two of the
package's test programs read `message` today, and the 0.1.0 release's `include/zext/node.h`
ships the old type. For the 0.2.0 release notes: a program that printed `record->message` calls
`zext_log_format(record, buf, sizeof buf)` with the catalog that ships beside the library and
prints `buf`; one that kept no catalog prints the event number and the arguments it is handed,
and the sentence is made later from the build id by the same tool.

Before its code walks, the step's proof of completion (estimates; each is measured at the step's
tip on the package library and the pico DLL by the package's recipe):

| Measure | Now | Target |
|---|---:|---:|
| record sites in the package's crates (`diag_*!`) | 115 | 115 events |
| the state machines' runtime's log calls (`vendor/sce`) | 39 | events through SCE's event seam (asked 2026-12-23), the `log` crate and its sentences out of the two images; on today's path until the seam lands |
| catalog, outside the image | none | about 115 events, about 8 KB |
| .rodata of the package library, sentences and `Display` texts | about 2,000 B | 0 |
| `core::fmt`'s bundle, .text: 25 functions (7,488 B) and `format_inner` (797 B) | 8,285 B | 0 |
| its .rodata: the decimal digits 200 B, jump tables 32 B, the pieces 139 B, pools 96 B | 485 B | 0 |
| its .data.rel.ro: the vtables 160 B, the pieces' array 16 B | 176 B | 0 |
| the log's own share of all three (.text 6,202, .rodata 1,715 and pools 1,523, .data.rel.ro 64) | 9,504 B | the event record's body, its bytes written apart: not 0 |
| the put path with the log on and no record written (Ir) | not read | no growth: one level compare |
| a record written (Ir) | not read | below today's: no formatting at the site |

The callers of the bundle, read by the measuring session on the same library: 24 functions at
59 sites, all on the path of a log record or a diagnostic but one, `PathTasks::of`'s
`alloc::format!` (`path_tasks.rs`, reached from `zext_open`), which joins a path's name and a
task's below it. That one is a step of its own, RL-12a, ahead of RL-12: a join of the two texts
with no formatting. With RL-12a and RL-12 the bundle leaves the image whole, about 8.9 KB.
The log is turned on by one chain, `abi/log-sink` to `wz-capi-pico/log-sink` to
`wz-session-core/log`, and stays on: the owner's ruling turns each diagnostic into an event, it
does not delete one. RL-13 is read again once RL-12 lands, on what is left of `core`'s 784 B
outside `core::fmt` (552 B).

The resolver of the pinned upstream checkout (`upstream_root()` of
`scripts/lib/upstream_citation_anchor_gate.py`) finds zenoh alone; a zenoh-c or zenoh-pico
citation of this note is read from a checkout at the pinned version that no resolver checks yet,
an extension of that gate.

### 7.9 Every item of the .rodata by its owner (RL-11)

Read on the package library of 7.1 (sha256 `385cab9b...`), by the same recipe: 662 items of
34,099 B and 444 B of alignment, the section's 34,543 B. Each item is given to the step that
deletes it, or written as a kind the reference library carries too; the item's reader is the
function that takes its address (for a table reached by offsets alone, the function that names
it in the source).

| Owner | Items | Bytes | strings | constants | other |
|---|---:|---:|---:|---:|---:|
| RL-10: the names of the policies and the limits and their tables | 18 | 10,339 | 5,152 | 5,155 | 32 |
| RL-12: the diagnostics' sentences, the words a log names a cause by, the format pieces | 154 | 4,296 | 3,710 | 518 | 68 |
| the initializers (another lane) | 20 | 3,176 | 124 | 2,960 | 92 |
| the state machines' runtime and the code it generates (SCE) | 53 | 2,718 | 366 | 1,136 | 1,216 |
| `core` (232 B of it `core::fmt`'s, out with RL-12) | 29 | 653 | 285 | 368 | 0 |
| features the reference library has not | 17 | 255 | 127 | 128 | 0 |
| the reference has the same: Mbed TLS | 114 | 5,973 | 1,080 | 4,277 | 616 |
| the reference has the same: jump tables of a match | 101 | 3,832 | 0 | 0 | 3,832 |
| the reference has the same: the code's literal pools and lookup tables | 118 | 1,216 | 0 | 1,216 | 0 |
| the reference has the same: the encodings' names | 2 | 904 | 0 | 904 | 0 |
| the reference has the same: a locator's keys | 10 | 625 | 500 | 125 | 0 |
| the reference has the same: the protocol's words | 26 | 112 | 112 | 0 | 0 |
| total | 662 | 34,099 | | | |

What each holds:

- RL-10: the policies' and the limits' ids (3,037 B and 1,671 B and 336 B of names), the limits'
  rows (2,368 B), the places' tables (656 B, 512 B, 328 B), `CAPACITY_LIMITS` (1,052 B, packed as
  the encodings' names are and first counted with them) and the joined names' offsets.
- RL-12: every sentence of a `Display` or a `diag_*!` record, the words a refusal is logged by
  (`CloseReason::as_str`, `Refusal::cause`, `LinkCauseKind::name` and their lookup tables), the
  names of the host's calls a failure names, and the 139 B of pieces; each becomes an event's
  number and typed arguments (7.8).
- The initializers: the blank images a region, a session's place, a group's rows and a pool are
  written from (1,064 B, 632 B, 224 B, ...): the other lane's (7.4).
- SCE: of the 16,787 B of constants, SCE's are 1,136 B (the chain walk's table 952 B, a rule's
  scan 96 B, two pools 64 B, a judged read 24 B); the jump tables of the generated selects and of
  the runtime's `get_current_state` are 1,216 B, and the machines' names 366 B. The three asks of
  7.7 take these.
- Features the reference has not: `ZENOH_RUNTIME` and `UHLC_MAX_DELTA_MS` (which no open of
  the pico ABI reads), the words of a runtime's parameters, `CLOCK_MAX_FORWARD_STEP_MS` and
  `clock-quality`, the `unixsock-stream`, `serial` and `ws` schemes, `multicast-peer`, and the
  default scouting locator: none is in the reference's .rodata.
- The kinds the reference carries too, read on its library (`readelf -p .rodata`): the
  encodings' names from `zenoh/bytes` on, a locator's keys (`iface`, `tout`, `join`), `/dev/random`;
  its C jump tables are 5,380 B against these 3,832 B.

Nothing is left without an owner, so RL-11 opens no step of its own: it is folded into RL-10 and
RL-12, and its other items are the steps' and the lanes' named above.

### 7.10 What is over the reference once every step lands

Read on 7.9's table, whose every byte has an owner; 7.5's 8,603 B counted the lines it had not
read as staying whole. From 34,543 B: RL-10 steps 1 and 2 take 8,284 (7.3's 7,948 and the
runtime ids 336), RL-12 4,296 and `core::fmt`'s 232, the SCE request 1,048, the initializers'
lane 1,500. That leaves 19,183 B, 5,387 over the reference; RL-10 steps B and A3 (7.3.1) take 1,840
more, which leaves 3,547. All of it is estimated.

| Over the reference | Bytes | Covered by |
|---|---:|---|
| the initializers (`region` 1,064, `place_session` 632, a group's rows 224 and the rest) past the 1,500 | 1,676 | the initializers' lane, if it deletes them whole; not in its estimate |
| the generated machines' jump tables (`sce_select`, `get_current_state`) | 1,216 | no step |
| the machines' names | 366 | RL-12b, if the names leave with SCE's event seam |
| `core` outside `core::fmt` | 421 | RL-13, not designed |
| features the reference has not (7.9) | 255 | no step: they stay on |
| RL-10's small items, SCE's pools and judged read | 303 | no step |
| the kinds both carry (Mbed TLS, jump tables, pools, names, keys) | -675 | |
| alignment | -15 | |
| sum | 3,547 | |

So with every step above at its fullest (1,676, 366 and 421) the section is still 1,084 B over.
At main 28cedd4587 it was 36,015 B; the pools' payback, landed since, was measured at 34,415 B,
128 over the library this table stands on, so 1,212 B are left with no step. 7.11 covers them.

### 7.11 The share no step covered: a match in one body, a key's bytes by a mask (RL-tables)

Read by a scan of the disassembly of the package library at 28cedd4587 for a jump through a table
of 32-bit offsets, none left unresolved: 178 tables in 137 functions, 5,776 B (488 of them the TLS
library's own), against the reference library's 49 in 42, 5,380 B. The two hold nearly the same
bytes, so the tables are not why the section is over; they are where the rest of it can be taken.

A. One match, one body (1,000 B, estimated). A match inlined in several functions leaves its
table in each:

| Match | Copies | Bytes past the first |
|---|---:|---:|
| `SendWireError` to `PublishError` (`publish_options.rs`) | 4 | 144 |
| `leg_outcome` (`push/put.rs`) | 4 | 144 |
| `TlsError::of` (`wz-tls-mbedtls`, `channel.rs`) | 8 | 112 |
| `ChainAdmission::named` (`ext_admit/chain.rs`) | 6 | 100 |
| `SendDeclareError::from` in `send_declare_entity_in` | 3 | 96 |
| `SessionTables::slots_of` | 3 | 56 |
| the other 12 matches | 2 or 3 each | 300 |

The body goes out of line and only the error reaches it: a success is answered before the call,
so a put that is sent pays nothing. `leg_outcome` reads the wire error twice, itself and through
`PublishError`; one match from `SendWireError` to the answer takes 48 B more.

B. A key's bytes (464 B to 0, estimated). `judge` (two copies) and `Pass::byte`
(`keyexpr_canon/pass.rs`) and `validate_keyexpr` each hold a table of 29 entries, `#` to `?`, of
which 24 or 25 are the default. The bytes that are only refused are tested first against one
64-bit mask; at most three values are left, and the compiler makes no table of fewer than four.

A and B leave the section 252 B under the reference (estimated), on the condition that every step
of 7.10 lands at its fullest. In reserve, and not planned: the generated machines' selects, 808 B
to about 424 with the transitions as one table of rows, which is SCE's to generate. No switch of
the compiler is used: it would move every function's code.

Proof: the scan again on the built library, the tables of A at one copy and none of B; the four
images; and the instructions of a put, a receive and a declare no higher. After RL-10's steps C
and E.

## 8. The imports of the package library

Read on the libraries of 7.1, built again by the same recipe (the same bytes), with
`nm -D --undefined-only`, 2026-12-23.

| Item | package library | reference library |
|---|---:|---:|
| undefined dynamic symbols | 82 | 113 |
| of them strong | 78 | 95 |
| of them weak | 4 | 18 (14 its own hooks left unfilled) |
| `inet_*` | 2 (`inet_ntop`, `inet_pton`) | 1 (`inet_pton`) |
| the `printf` family | 0 | 0 |

The cell is the package library's: fewer imports. Its one import the reference has not of the
same kind is `inet_ntop`, called at one place, the session core's writer of an address's text
(`TextOut::push_ip` with `host-address-text`, `text_out.rs`); glibc's `inet_ntop` calls
`__sprintf_chk` inside the C library, which is no import. The reference's source writes an
address's text with `inet_ntop` and `snprintf` too, but its common library does not link that
function: no root of the 123 rows reaches it.

### 8.1 Which path brings `inet_ntop`

Read by the measuring session on the chain of calls of the same library: `inet_ntop` is called
at one place, `address_text::host::write_ip` under `text_out::address_text` (521 B on the
path's floor), from 11 roots. Every writer of an address's text comes to that one place:
`face::member_end`, `AppLinkTable::aim_group`, `AddrText`'s `Display` in the diagnostics, and
`EndpointText::write` under `begin_at` (where the S2 lane's stack peak is, the fifth path);
`ws_link`'s host text is not linked. `EndpointText::write` writes a whole endpoint and hands its
address to `address_text`, so the two are not two bodies of one job.

Why the host's library writes it: the pico preset's `os-host` names `host-address-text`, so an
address's text is `inet_ntop`'s, as zenoh-pico's links write theirs, and the core's own writer
(`own_ip_text`, `text_out.rs`) is not linked; the two differ on an IPv4-compatible IPv6 address
alone. The writer without the C library already exists: no step writes a new one.

Each path, by what the reference library does:

| Path | The reference library | Verdict |
|---|---|---|
| `AddrText` in the diagnostics | logs nothing at its release level | out with RL-12: the record carries the address's bytes as a typed argument |
| `face::member_end`, the `udp/` locator of a group member's end, for its row and its snapshot | keeps a multicast peer's address as bytes and writes no text of it (no `inet_ntop` import) | a feature difference: wz reports the member's locator as zenoh does |
| `AppLinkTable::aim_group`, the destinations of an application transport's group link | has no application transport | a feature difference |
| `EndpointText::write` under `begin_at` | writes no endpoint's text in the 123 rows | a feature difference, the S2 lane's to weigh with its stack |

So no step opens here: once RL-12 lands, `inet_ntop` stays for three features the reference
has not, and the import is theirs.
