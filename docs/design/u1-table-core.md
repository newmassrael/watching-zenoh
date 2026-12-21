# One non-generic core for the session's tables

Status: in progress, 2026-12-07.

The typed copies of the session's tables made one untyped body each: step 3 of `plan.md` section
5.2's U1 and K of `docs/design/u1-one-session-core.md`, in the session core's storage files
(`bounded.rs`, `slot_map.rs`, `row_pool.rs`, `id_map.rs`, `key_arena.rs`). The figures of each
family are the size gate's, `deploy/inline_copies.json` (case `pico-api-coop-nostd`).

## 1. What the core already is, and what is left

The tables' code is already one untyped core where a lane put it: a slot map's free list, generations,
pins and bound (`slot_map::Core`, `RawSlots`, `find_row`, `next_row`, `take_lent_slot`), the peers'
pools on one chain table (`slot_map::ChainSlots`, rowstore RS3), a pooled table's walk and reserve
(`row_pool::RawRows::step`, `reserve`), a lent sequence grown by stride (`bounded::push_erased`) and
its rows dropped by one walk (`bounded::drop_rows`). What is left is the typed code around those calls,
inlined into every caller of every row type.

The size gate's reading of the twin (`deploy/inline_copies.json`: copies, bytes outside the family's
own body) names it family by family. The families of these files that weighed over 600 B when the
steps were planned:

| family | what a copy is |
|---|---|
| `bounded::rows` | `LentSeq::rows`: the first row or a dangling one |
| `slot_map::get` (hot) | the call of `find_lent_row` and the row's `None` |
| `bounded::deref` | a slice of the rows |
| `key_arena::as_str` (hot) | the key's text where it lies |
| `bounded::as_slice` | a slice of the rows |
| `bounded::push` | `LentSeq::push`: the room's check, the row's place, the length |
| `slot_map::find` | the policy's columns read and the call |
| `bounded::drop_from` | `LentSeq::drop_from`: the length cut, the tail's place, the call of `drop_rows` |
| `bounded::deref_mut` | a slice of the rows, to change |
| `row_pool::next` | the walk's step and the kind's read of its row |
| `bounded::drop` | `LentSeq`'s and `ZeroOption`'s drop, the first through `drop_from` |
| `bounded::as_mut_slice` | a slice of the rows, to change |
| `row_pool::lent_space` | the directory's read and the kind's space |
| `bounded::retain` | `LentSeq::retain`: the walk, `remove` inlined in it, the closure |
| `slot_map::next_in`, `next_from` (hot) | the fan's walk |
| `row_pool::iter` | a walk's start |
| `slot_map::iter` | a walk's start |
| `id_map::lend` | a peer's id table lent its pool |
| `id_map::into_entries` | the walk out of an id table |
| `slot_map::find_mut`, `insert`, `discard`, `remove`, `entry`, `get_mut` | the typed halves of a row's insert and removal |
| `row_pool::start`, `lay` | a walk's first place, a pool's layout |
| `bounded::remove` | `LentSeq::remove`, its panic's text among it |
| `id_map::lend_ref`, `release`, `find` | the typed halves of an id table's reads |
| `key_arena::text`, `peer_rows` | a key's text, the directory's read |

The hot families (`slot_map::get`, `next_in`, `next_from`, `key_arena::as_str`) stay in line: the
receive, the delivery and the put keep them for their instructions, each with its reason in the gate.

## 2. The rule each step applies

A family whose copy is more than a call's arguments becomes one out-of-line body of no type
parameter, its row type a value (the stride, the drop as a function of the row's type); the typed
wrapper keeps only what the type alone can do (the cast of the row's place, the move of a value in or
out). A family whose copy is a call already (`rows`, `deref`, `as_slice`) is not moved: a call costs
what its copy does. No hot family moves, and no step adds a lock, an allocation or a panic.

## 3. Steps

Each is one commit of the session core alone, keeps every test, adds the tests that turn red if it is
undone, and is read on main's explain (the language area's `wz_session_core::bounded` and the sessions
area's `slot_map`, `row_pool`, `id_map`, `key_arena`) and on the gate's rows of its families, which only
fall.

| step | change | families | twin (est.) |
|---|---|---|---:|
| T1 | a lent sequence's push, removal, retain and cut of its tail one body each over the rows' stride (`take_row_erased`, `remove_erased`, `retain_erased`, `drop_tail_erased`), the typed halves the write and the read of one value | `bounded::push`, `remove`, `retain`, `drop_from`, `drop` | -2,500 to -4,000 |
| T2 | an id table's lend, walk out, release and find over the pooled rows' untyped bodies | `id_map::lend`, `into_entries`, `lend_ref`, `release`, `find` | -1,500 to -2,500 |
| T3 | a slot map's typed insert and removal halves (`insert`, `discard`, `remove`, `entry`, `find_mut`) as thin wrappers of the raw bodies, the policy's columns read in them | `slot_map::find`, `find_mut`, `insert`, `discard`, `remove`, `entry` | -1,500 to -3,000 |
| T4 | a pooled table's walk start and step with the kind's read as a value | `row_pool::iter`, `next`, `start` | -1,000 to -2,000 |

What is not a step here: the per-policy forms of the peers' id tables (`FixedIdMap` in a region,
`CountedIdMap` on use) onto the chain table is rowstore's RS4 and RS5, which rowstore read as adding pool
code to the client that links none; and the entity tables' merge into one store with the kind as data
is entity-machine's E3. Both are named in `docs/design/u1-one-session-core.md` section 6.

Not a step either: erasing the cooperative engine's link type at the link boundary, so that its job
bodies are made once. A build of the C API links one engine type: read on 2026-12-06, every engine
symbol of the cooperative client build carries the same link type, and the bodies of functions made
more than once come to some 3 KB over one copy each, none of them the engine's. Erasing the type
saves no body and adds an indirect call to every call on a link. What is left of the tables' typed
copies is a lent table's columns read where it is lent (`SpanCols::place`). Taken out of line alone
it hands back three words, which a call costs as much as the inline reading (it was read larger), so
it falls only where the lend and the operation become one call, as `SlotMap::get_in` and
`get_mut_in` are; the walks keep theirs, being hot.

### 3.1 State of the steps

Read on main at `9d23f37f95` (2026-12-07), by the bodies each row names. A step is done when the bodies
its row names are on main, partly when some are, open when none are.

| step | state | commit | what is on main | left, and whose it is |
|---|---|---|---|---|
| T1 | done | `ff749cdd76` | the row's four bodies, each out of line over the rows' stride (`bounded.rs` @ `unsafe fn take_row_erased`, `remove_erased`, `retain_erased`, `drop_tail_erased`) | nothing |
| T2 | done | `3225fee07c` (the walk out), `a325f5c7ca` (the find through a lend), `343d379cf3` (the bind and the unbind through one), Change-Id `I4cef3f856ddb` (the walk, the counts and the repeats' clear) | every operation of a pooled id table through a lend is one call, the read of the space in its untyped body: the find (`row_pool.rs` @ `unsafe fn find_lent_id`), the bind and the unbind (`unsafe fn bind_lent_place`, `unsafe fn take_lent_id`) and the start of a walk (`fn over_lent`), reached by `PeerIds::find_lent`, `bind_lent`, `unbind_lent` and `entries_lent`. A table beside its keys is read through them (`id_map.rs` @ `for PairedIds<'a, T, H>`). A count, a refusal counted and the refusals read no space (`count_lent`, `count_refused_lent`, `refusals_lent`). The peer's repeats have no lent form: each operation is lent their space for itself (`id_map.rs` @ `pub trait AliasTable<H>: Default`), and the key expressions the session declared bind, unbind and count the same way (`declared_keyexprs.rs` @ `macro_rules! lent_ids`). The release is one out-of-line body for each value type (`id_map.rs` @ `unsafe fn release` of `PooledIdMap`, from `50e3c768a9`), and a reset is that body (`reset_lent`). A whole lend (`PeerIds::lend`, `lend_ref`) is what a policy that keeps its rows in the table answers these with, and what the tests read | nothing |
| T3 | partly | `2e10da956f`, `f4739414de`, `73157a09aa`, `8fa81e2867`, `0e2ced74c0` and the keyexpr change | a lent table's find, its find to change and its walk are one call each, the columns read inside it (`slot_map.rs` @ `fn find` of `SpanCols`, `pub fn get_in`, `get_mut_in`, `iter_in`, `next_from_in`); a slot is added to every span table by one body. The typed removal and discard were wrappers of the raw body in the base (`slot_map.rs` @ `pub fn remove(&mut self, handle: RawHandle)`). The key expression rows a declaration tells, untells or holds again are changed through `get_mut_in` (`session_tables.rs` @ `fn keyexpr_mut`), not a whole lend | the columns read where an insert, a removal or an entry is lent (`slot_map.rs` @ `fn place(&self, lend: SetHandle)`), which falls only where the lend and the operation become one call (the last paragraph of this section). A lend made for one operation alone is left at four places, each one table's (`retract_keyexpr` and the retired keyexpr's removal through `into_entry`, a write filter's `discard`, a pending get's `release` and `into_entry`), where one out-of-line body of the operation is a body more than the copy it saves. T3's own; it waits on nothing |
| T4 | done | `3225fee07c` | the walk's start and step are one body each with the kind's shape a value (`row_pool.rs` @ `struct RawWalk`, `fn over`, `fn next(&mut self, shape: &RowShape)`); the typed `Rows` and `RowsMut` keep the kind's read of the row | nothing |

Totals: 3 done, 1 partly, 0 open, 0 withdrawn. What can start now: the rest of T3.

What no step has yet is its reading. Section 3 reads a step on the gate's rows of its families, and
the twin's rows in `deploy/inline_copies.json` were not read again after T1 or T4 landed, so neither
step's fall is recorded there; the reading is a twin image built at a SHA that holds both.

## 4. What this note does not claim

The per-copy figures are the gate's reading divided by its copies; a step's estimate is that figure less
a call's arguments, times the copies. Each is read on main's build at the step's SHA and taken back if
its families do not fall.
