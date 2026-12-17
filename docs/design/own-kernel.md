# The ownership kernel: one trusted base for counts, claims and lent places (lane own-kernel)

Status: design, 2026-12-18. Kind: structural replacement `own-kernel` (CLAUDE.local.md, judgement
kind 2); its register rows are `deploy/size-steps/register/OK-*.toml`. Nothing here was built or
run; every count below is read from the tree at `origin/main` of 2026-12-17 by the commands named,
every byte figure from the size ledger's explain reports of 2026-12-17 (marked [measured]), and
every other figure is this note's estimate (marked [estimate]).

## 1. Why: two defects of one shape, and why nothing caught them

1. `crates/wz-runtime-coop/src/kept.rs` @ `.then_some(Self { value })`: `Shared::retain_live`
   built the holder before it knew whether the count was taken. `bool::then_some` evaluates its
   argument eagerly, so on the refused path (the count is 0) a holder that owned no count was made
   and dropped, its drop gave back a count it never took, and the count wrapped from 0 to
   `usize::MAX`. The engine's reach (`crates/wz-capi-coop/src/engine/reach.rs` @
   `unsafe { Shared::retain_live(engine.cast::<E>()) }`) and both holds of
   `crates/wz-capi-coop/src/engine/hold.rs` take that path.
2. `crates/wz-session-mcu/src/group_drive/lent_tx.rs` @ `free.then_some(PlacedBatch(self))`: the same
   shape with a one-holder flag. A refused claim made a `PlacedBatch` and dropped it, and its drop
   (`self.0.taken.set(false)`) freed the place the first holder still wrote; the next claim then
   handed the same `UnsafeCell` bytes to a second holder (two `&mut` to one buffer).

Lane preset-wire fixed both (`fix(kept): Make no holder of a value a refused reach did not count`,
Change-Id `I93cf52c474ee1d260517916754d3bb4f16cccb16`, and `fix(session-mcu): Free a group's send
place only from its holder`, Change-Id `Ifcd1673155206ddb5f9f8138c864f944034f18ab`, in the landing
queue on 2026-12-17): the holder is made under `if taken`, `Kept::release` became a
compare-and-swap of `checked_sub(1)` that leaves a count at 0 where it is (a test build stops there,
a release build does nothing), and a test holds the count to a one-integer model over 64 seeded
orders of 256 takes and releases. This note builds on that fix and does not touch it.

Why the tree did not catch them:

- The tests asserted results, not invariants. The test of `retain_live` checked that the refused
  reach is `None` and never read the count after it; the test of the send place called the refused
  claim and then dropped the first holder before it claimed again, so the flag the refused claim
  cleared was never observed.
- The interpreter lane (Vmiri) is opt-in and its units (`scripts/lib/verify_plan.py`, `UNITS`) name
  no test of `kept.rs`. Even run, Miri judges undefined behaviour, and a wrapped count is not
  undefined behaviour until a later drop frees memory a holder still reads; a test that never reaches
  that drop passes under Miri too.
- The mutation lane's scopes (`deploy/mutation_ratchet.json`) hold no ownership primitive.
- No rule says where `unsafe` may be: 6,581 unsafe blocks lie outside tests in 54 crates (section 2),
  and the count protocols among them are written again in each crate, with four different overflow
  policies and one underflow check (2.3).

The defect is a class, not two lines: a value whose drop gives something back is constructible on a
path where nothing was taken. The fix guards the class at run time, where it arrives; the textbook
answer removes it before run time, in three parts, and this note is their design: make the trusted
base small and in one place (2, 3), make the illegal state unrepresentable (3.2), and prove the
contract by machine (4).

## 2. The inventory (a)

### 2.1 How it was counted

Every tracked `crates/**.rs` file holding the token `unsafe` (1,048 files), read whole; a file under
`tests/`, `benches/`, `examples/`, `fuzz_targets/`, named `tests.rs` or `*_tests.rs`, or of a
crate that exists for tests (`wz-integration-tests`, `wz-fuzz`, `wz-e2e-*`, the `*-test-support`
crates) is test code, and so is a `#[cfg(test)]` or `#[cfg(all(test, ..))]` module inside a file,
taken out by its braces. A block is `unsafe {`, a function `unsafe fn` or `unsafe extern "C" fn`, an
impl `unsafe impl`, an export `#[no_mangle]` / `#[unsafe(no_mangle)]`. The count is lexical (a
comment or string holding the words is counted); the gate of step OK-5 counts on the token stream
(`wz-corpus`'s `strip`, the stripping `host_lock_gate` already uses) and its first run replaces
these figures.

Whole tree: 6,581 blocks, 4,490 functions, 755 impls, 1,984 exports outside tests; 7,620 more
blocks in test code. Two crates state `#![forbid(unsafe_code)]`: `wz-package-face` and
`wz-package-slot`. 64 crates hold no `unsafe` at all and state nothing.

### 2.2 By class

Each crate is put in the one class its unsafe code serves; figures are non-test blocks / functions /
impls.

| class | what its unsafe owns | crates |
|---|---|---|
| door | the C ABI: a pointer a C program hands in is read as a value, a value is handed out as a pointer | `wz-capi-c` 1823/1122/33 (891 exports), `wz-capi-pico` 1114/1792/157 (969 exports), `wz-capi-dissect` 210/99/4, `wz-capi-replay` 8/3/0, `wz-capi-pico-ext` 0/18/0, `wz-capi-core` 14/8/7, `wz-plugin-abi` 0/7/2, `wz-volume-abi` 0/12/2, `wz-plugin-example` 2/9/0, `wz-volume-example` 18/16/0, `wz-msvc-runtime` 5/43/0, `wz-cdylib-runtime` 5/14/2 |
| ownership | counts, weak counts, one-holder claims, values placed in counted memory, arena lending, zero-valid layouts | `wz-runtime-coop` 366/244/35, `wz-session-core` 754/352/247, `wz-capi-coop` 474/131/61, `wz-capi-port` 140/165/42, `wz-heap` 67/51/11, `wz-ext-pubsub` 176/98/28, `wz-node-time` 21/16/7, `wz-session-mcu` 37/11/22, `wz-zenoh-keyexpr` 73/33/2, `wz-zenoh-buffers` 4/8/0, `wz-zenoh-util` 12/6/0, `wz-router-core` 9/7/1 |
| lock | the host's lock word, condition, once, and the model checker that replaces them | `wz-host-sync` 178/61/15 |
| platform | system calls and their structures | `wz-runtime-posix` 314/22/9, `wz-platform` 54/25/7, `wz-host-net` 36/0/0, `wz-dgram-dest` 36/2/0, `wz-packet-socket` 19/0/0, `wz-host-file` 17/0/0, `wz-runtime-tokio` 94/17/9, `wz-runtime-zephyr` 61/6/2, `wz-runtime-freertos` 9/2/1, `wz-link-lwip` 162/23/9, `wz-tls-mbedtls` 59/9/13, `wz-zenoh-shm` 91/31/16, `wz-shm-host` 9/0/0, `wz-storage-volumes` 24/4/3, `wz-zenoh` 25/5/1, `lwip-sys` 0/1/0, `freertos-sys` 0/1/0, `zenoh-pico-sys` 0/1/0, `wz-runtime-core` 2/5/0 |
| hardware | registers of a device | `wz-eth-mac-cyt4bf` 18/4/1, `wz-eth-mac-lan9118` 2/1/0, `wz-mcu-stack` 3/2/0, `wz-mcu-clock` 2/0/0 |
| incidental | a few blocks in a crate whose work needs none (`from_utf8_unchecked`, `get_unchecked`, a `Send` impl) | `wz-capture` 7/3/1, `wz-zenoh-macros` 7/0/0, `wz-ap-demo` 6/0/1, `wz-zenoh-ext` 4/0/0, `wz-app-schema` 2/0/0, `wz-zenoh-config` 2/0/0, `wz-zenoh-codec` 2/0/0, `wz-zenoh-protocol` 1/0/0, `wz-zenoh-result` 1/0/2, `wz-driver-tokio` 1/0/0, `wz-cdylib-build` 1/0/0, `wz-mcu-session-acceptor` 0/0/1, `wz-mcu-multicast-e2e` 0/0/1 |

The ownership class is the subject of this note: it is where the two defects were, and it is the
one class whose contract (who owns what, for how long) is the same in every crate and so can be
written once. The modules of that class with the most unsafe code, as a map for the steps:
`wz-runtime-coop` `erased_socket.rs`, `link_cells.rs`, `kept.rs`, `executor.rs`, `once_rows.rs`;
`wz-session-core` `bounded.rs`, `slot_map.rs`, `row_pool.rs`, `id_map.rs`, `on_use.rs`,
`key_arena.rs`, `byte_cells.rs`, `row_link.rs`; `wz-capi-coop` `engine/direct.rs`, `engine.rs`,
`engine/group.rs`, `arena.rs`; `wz-capi-port` `lodge.rs`, `lib.rs`, `cancellation.rs`, `column.rs`;
`wz-heap` `chunks/shared.rs`, `chunks.rs`; `wz-ext-pubsub` `advanced_subscriber/host.rs`.

### 2.3 The count protocols: one contract written fifteen times

Every place outside tests that counts holders and acts on the last one (`fetch_sub(1, ..)` compared
with 1, or its `Cell` form), with how it treats a count past its bound and a count let go below zero:

| primitive | where | taken | past the bound | below zero | what the last does |
|---|---|---|---|---|---|
| `Kept` / `Shared<T>` / `KeptHold` | `wz-runtime-coop/src/kept.rs` | `retain`, `retain_live` (refuses at 0) | saturates (`MOST_HOLDERS`, kept for ever) | left at 0 by `checked_sub`; a test build stops (the preset-wire fix) | runs `last` (drop in place or free the box, give back the arena's count) |
| `TimeBaseHold` | `wz-node-time/src/time_base.rs` | `clone`: `fetch_add` | not checked | not checked | retires the base, gives it to `POOL` |
| `ColumnHold` | `wz-capi-port/src/column.rs` | `another` | not checked | not checked | runs the engine's finisher |
| lodge strong / weak | `wz-capi-port/src/lodge.rs` | `own_hold`, `own_hold_if_standing` (refuses at 0), `own_keep` | strong: refused (`checked_add`); weak: not checked | not checked | strong: drops the value; weak: gives the place back |
| `_z_rc_*` doors | `wz-capi-pico/src/handlers.rs` | `_z_rc_increase_strong` / `_weak`, `_z_rc_weak_upgrade` | pico's lazy bound: the count is raised, then `Z_ERR_OVERFLOW` | not checked | clears the value; the last weak frees the block |
| `SharedLast` | `wz-capi-pico/src/last_timestamp.rs` | `clone` | saturates (`MOST_HOLDERS`) | not checked | frees the block |
| payload block `refs` | `wz-capi-pico/src/bytes.rs` | `share` | refused past `isize::MAX` | not checked | gives the block or the receive buffer back |
| reply `Holders` | `wz-capi-pico/src/get.rs` | `hold_once_more` | refused (`Z_ERR_OVERFLOW`) | not checked | drops the reply |
| query `copies` | `wz-capi-pico/src/query.rs` | `hold_once_more` | refused (`checked_add`) | not checked | ends the deferred query |
| `kernel_holds` | `wz-capi-coop/src/engine/direct.rs` | `fetch_add` at a join | not checked | not checked | drops the row's kernel |
| `joined_links` | `wz-capi-coop/src/engine/direct.rs` | `fetch_add` at a join | not checked | not checked | ends the face |
| deliveries `active` | `wz-capi-coop/src/engine/deliveries.rs` | `fetch_add` | not checked | not checked | wakes the waiter |
| `RowHold` | `wz-session-core/src/row_link.rs` | `hold` (counted before the resolve, given back on a miss) | not checked | not checked | lets a reclaim proceed |
| linkstate fan `live` | `wz-router-core/src/linkstate_pending.rs` | `branch_started` | not checked | `debug_assert!` only | sends the closing final |
| `Session` `strong_counter` | `wz-zenoh/src/api/session.rs` | `clone` | not checked | not checked | closes the session (memory stays an `Arc`'s) |
| posted `owed` | `wz-runtime-posix/src/windows/posted.rs` | posted completions | not checked | not checked | ends the wait |

Fifteen protocols, four overflow policies (saturate, refuse, raise-then-refuse, none), two underflow
checks (`kept.rs` since the fix, and a debug assertion). Each is a few lines and each was reviewed
on its own; the defect of section 1 was in the most carefully written of them.

### 2.4 The other unsafe contracts of the ownership class

`unsafe trait` declarations outside tests, each a promise its implementer makes by hand, and the
`unsafe impl` lines that name them (lexical count, tests included):

| trait | where | promise | impls |
|---|---|---|---:|
| `ZeroEmpty` | `wz-session-core/src/bounded.rs` | the all-zero bytes are a valid, empty value that owns nothing (`bytemuck::Zeroable` with emptiness) | 80 |
| `ZeroSeqs`, `ZeroTables` | `wz-session-core/src/bounded.rs` | as `ZeroEmpty`, of sequences and tables | 4, 2 |
| `LaidOut`, `Described` | `wz-session-core/src/bounded.rs` | a region's layout is what its descriptor says | 1, 2 |
| `LimitField` | `wz-session-core/src/limit_binding.rs` | a field read by offset is of the type named | 100 |
| `RowKind` | `wz-session-core/src/row_pool.rs` | a row's slot holds that kind | 2 |
| `PlaceStore` | `wz-session-core/src/face_table.rs` | a face's place is stored where read | 2 |
| `RowsPublished`, `ToldState` | `wz-session-core/src/session_tables.rs`, `session_tables/told.rs` | a row is published before it is read | 4, 2 |
| `HalfLock`, `AtomicFlag` | `wz-session-core/src/observer.rs`, `runtime_cell.rs` | the type is the lock or flag it says | 6, 2 |
| `FaceParts` | `wz-runtime-coop/src/link_cells.rs` | a face's parts lie where lent | 7 |
| `ConfinedOwner` | `wz-runtime-coop/src/sync.rs` | the owner is reached by one context | 13 |
| `HeldPast` | `wz-capi-coop/src/engine.rs` | a value outlives the turn that holds it | 2 |
| `RawMutex`, `ConstRawMutex` | `wz-host-sync/src/raw.rs` | the lock excludes | 5, 3 |
| `SizedIn`, `SizedOut` | `wz-capi-c/src/sized.rs`, `wz-capi-pico/src/sized_in.rs`, `sized.rs` | a C struct's bytes are of the Rust type (door class) | about 56 and 42 in each crate |
| `SafePolicy`, `ResideInShm` | `wz-zenoh-shm` | upstream's, kept as the preset has them | 4, 1 |

`ZeroEmpty` is the largest hand-written promise of the class. Lane session-open-s1c-1216 has a
checked way to make it (`zero_empty!`, every field named, each field itself `ZeroEmpty`, so a
`NonZero`, `NonNull`, reference or forgotten field does not compile) on branch
`oi2-zero-check-1217` (`refactor(core): Implement ZeroEmpty only by naming every field`, Change-Id
`I82467ba87ec0aa104dd7eebb562d6dcbdb580f38`); about 70 hand-written `unsafe impl ZeroEmpty` remain in
`wz-session-core`, `wz-capi-coop` and `wz-ext-pubsub` (`bounded.rs` 25, `slot_map.rs` 5,
`advanced_subscriber/host.rs` 4, `session_tables.rs` 3, `on_use.rs` 3, two each in ten more modules).
The kernel takes the trait and the macro (step OK-4b): `ZeroEmpty` becomes a kernel trait whose only
implementations are the scalars the kernel states and the `zero_empty!` expansions, and a
hand-written `unsafe impl ZeroEmpty` outside the kernel is a finding of the inventory gate (OK-5),
whose table starts at today's count and only falls.

### 2.5 The same shape elsewhere

Every `.then_some(` in `crates/` (789) whose argument constructs a value, read against the 583
types of the tree with a `Drop` impl. A `.then(|| ..)` is lazy and is not the shape.

| site | built eagerly | its drop | verdict |
|---|---|---|---|
| `wz-runtime-coop/src/kept.rs` @ `.then_some(Self { value })` | `Shared<T>` | gives back a count | defect 1, fixed by preset-wire |
| `wz-session-mcu/src/group_drive/lent_tx.rs` @ `free.then_some(PlacedBatch(self))` | `PlacedBatch` | clears the place's `taken` | defect 2, fixed by preset-wire |
| `wz-runtime-posix/src/interfaces/netlink.rs` @ `(fd >= 0).then_some(Self(fd))` | `Socket` | `close(fd)` | `close(-1)` on the refused path: `EBADF`, no harm, the same shape |
| `wz-runtime-posix/src/net.rs` @ `(fd >= 0).then_some(Self { read: fd, write: fd })` | `FdWake` | `close` both | as above |
| `wz-integration-tests/src/lib.rs` @ `(rc == 0).then_some(Self { _file: file })` | a lock file holder | closes the file | the file closes either way: no defect |
| `wz-tls-mbedtls/src/es256.rs` @ `(rc == 0).then_some(Self { identity, point })` | `PsaSigner` (a borrow) | none | no defect |
| `wz-session-core/src/slot_map.rs` @ `.then_some(Pinned { handle })` | `Pinned` | none (`unpin` is explicit) | no defect today; one `Drop` impl away from one |
| the other constructor sites (`scout.rs`, `look_up.rs`, `row_pool.rs`, `byte_cells.rs`, `ts_stack.rs`, `advanced_subscriber/state.rs`, ...) | values with no `Drop` | none | no defect |

The eager combinators `ok_or`, `unwrap_or`, `or`, `and`, `map_or`, `xor` were read the same way:
none builds a value with a `Drop` impl on a path that discards it. The gate that refuses the shape
lexically belongs to the gate-layer lane (5.3); the kernel removes its cause for every kernel type,
since none of them can be built on a path where nothing was taken (3.2).

## 3. The kernel (b)

### 3.1 Where it lies

A crate of its own, `crates/wz-own`, layer `sys` (rank 0 of `docs/design/crate-layers.md`),
`no_std`, no allocator, no dependency but `portable-atomic` where the target has no native atomics
and `wz-host-sync` under `model` alone, for the model checker's atomics (the same seam as
`wz-runtime-coop/src/atomic_model.rs`). A crate and not a module of `wz-runtime-coop`, because the
counts of section 2.3 lie in crates below the runtime (`wz-session-core` at rank 3, `wz-capi-port`
and `wz-node-time` at rank 4) and beside it, and because a crate is the unit every verifier of
section 4 is pointed at: Kani, Miri, the model checker, cargo-mutants and the inventory gate each
take one package.

The kernel states `#![no_std]`, `#![deny(unsafe_op_in_unsafe_fn)]`, and the clippy lints
`undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block` and `missing_safety_doc` at deny. Its
modules, each the owner of one contract:

| module | owns | public face |
|---|---|---|
| `count` | a count of holders: its word, retain, retain while live, release, the last run | `Count<W>` (W the word's width, `usize` or `u32`, so no count grows), `DynCount` (the word and its `last` function, for holders that keep only the count's place: `Kept` today) |
| `owed` | the evidence that one count was taken and is owed back | `Owed<L>`, `unsafe trait CountLayout` |
| `claim` | a one-holder flag | `ClaimFlag`, `Claim<'a>` |
| `lent` | a place of an arena lent once, by its generation | `Lent<'a, T>`, `LendSlot` (step OK-4a) |
| `zero` | the all-zero-valid promise | `unsafe trait ZeroEmpty`, `zero_empty!` (step OK-4b) |
| `raw` | the counts a C program holds by pointer, which no Rust type can carry | `unsafe fn retain_raw`, `release_raw`, `upgrade_raw` (the doors' face) |
| `fatal` | the end of the program for a broken invariant | `fn trap() -> !` |

### 3.2 The evidence token (typestate)

The single rule: **a value whose drop gives something back is made only from the evidence that it
was taken.** The evidence is a type only the kernel constructs.

```rust
/// One count taken of the value at `at`, owed back: given back by its drop, or carried by the holder
/// made from it. Only `Count` makes one; nothing makes one on a path where no count was taken.
#[must_use = "a count taken and not kept is given back at once"]
pub struct Owed<L: CountLayout> {
    at: NonNull<L::Target>, // private: no struct literal outside this module
    _owns: PhantomData<L>,
}

/// Where a held value's count lies, and what its last holder does.
/// # Safety
/// `count` answers the count of the value at `at` while a count of it is held, and `last` is run
/// once, by the last release, on that value alone.
pub unsafe trait CountLayout {
    type Target;
    fn count(at: NonNull<Self::Target>) -> NonNull<DynCount>;
    unsafe fn last(at: NonNull<Self::Target>);
}

impl<L: CountLayout> Owed<L> {
    /// The count of a value just written, its first holder's.
    /// # Safety: `at` is a value whose count was written by `DynCount::first` and handed to no one.
    pub unsafe fn first(at: NonNull<L::Target>) -> Self;
    /// Another count of the value `self` holds; saturates as `Kept::retain` does today.
    pub fn another(&self) -> Self;
    /// A count of the value at `at` while a holder is left; `None`, and nothing taken, at 0.
    /// # Safety: the count's place stands.
    pub unsafe fn retain_live(at: NonNull<L::Target>) -> Option<Self>;
    pub fn at(&self) -> NonNull<L::Target>;
    /// The pointer, the count handed over to a holder that keeps only the pointer.
    pub fn into_raw(self) -> NonNull<L::Target>;
    /// # Safety: `at` is what `into_raw` answered, handed back once.
    pub unsafe fn from_raw(at: NonNull<L::Target>) -> Self;
}
impl<L: CountLayout> Drop for Owed<L> { fn drop(&mut self) { /* DynCount::release; last on 1 */ } }
```

A holder is a newtype over `Owed` and has no `Drop` of its own:
`pub struct Shared<T>(Owed<HeldAt<T>>)`, `pub struct EngineHold<E>(Shared<E>)`. So:

- the refused path of `retain_live` holds no `Owed` and cannot make a holder: `then_some(Shared(..))`
  does not compile without an `Owed` in scope, and the only one is inside the `Some` the caller
  maps (`Owed::retain_live(at).map(Shared)`); the `if taken` of the fix becomes the only form the
  compiler accepts;
- a holder's drop is the `Owed`'s, so a holder gives back exactly the count it was made from;
- `count = number of live Owed` holds by construction, `Owed` being affine (moved, never copied):
  every increment produces one `Owed`, every `Owed` is dropped once.

The trusted surface that remains is `Owed::first` and `Owed::from_raw` (two `unsafe fn`, the
places a raw pointer re-enters the typed world) and the `CountLayout` implementations (one per
layout: `HeldAt<T>` of `kept.rs`, and one per protocol of 2.3 ported in OK-3). The inventory gate
holds the number of `unsafe impl CountLayout` and of `from_raw` calls outside the kernel (OK-5).

The claim is the same rule over a flag:

```rust
pub struct ClaimFlag(AtomicBool); // the byte the Cell<bool> of TransmitPlace holds today
pub struct Claim<'a>(&'a ClaimFlag); // private field: made by try_claim alone
impl ClaimFlag { pub fn try_claim(&self) -> Option<Claim<'_>>; } // swap(true, Acquire)
impl Drop for Claim<'_> { fn drop(&mut self) { self.0 .0.store(false, Ordering::Release) } }
```

`PlacedBatch` holds a `Claim<'static>`: a refused claim holds no `Claim`, and the flag is cleared
by nobody but the holder that set it.

### 3.3 The release's refusal at 0 becomes unreachable, then a trap

Since the fix, `Kept::release` is a compare-and-swap of `checked_sub(1)`: a release on 0 leaves the
word and is refused (a test build stops on `debug_assert_ne!`, a release build does nothing). That
branch is the run-time guard of a broken invariant: some code gave back a count it did not hold.

OK-1 makes the branch unreachable by type: every release is the drop of an `Owed`, and every
`Owed` is one increment (3.2), so a release on 0 needs `Owed::from_raw` misused or a `raw` door
misused, the two places the inventory gate counts. The Kani proof of I3 states it: over every
sequence of kernel operations without `from_raw`, the refusal is never reached.

OK-2 then says in the code what the type shows. A branch that cannot be reached is not a case to
tolerate: reached, the kernel is broken and some holder's value is gone or about to be, and there is
no safe way on. So the compare-and-swap loop returns to one `fetch_sub` (smaller: one locked
exchange where the loop holds a load, a compare and a retry), and its `before == 0` calls
`fatal::trap()`: `std::process::abort()` with `std`, and the architecture's trap instruction without
it (`udf` on Arm, `ud2` on x86, `unimp` on RISC-V, what `core::intrinsics::abort` lowers to, written
with `asm!` because the intrinsic is unstable). Not a panic: a panic unwinds in a `std` build and runs
drops of values whose counts are already wrong. A `fetch_sub` on 0 writes the wrapped word before the
trap, which is harmless because nothing runs after the trap. This is `Arc`'s answer to its broken
invariant at the top (it aborts past `isize::MAX`) applied to the bottom; the kernel keeps wz's
saturation at the top (`MOST_HOLDERS`, the Linux `refcount_t` policy: a count past the bound is
leaked, never wrapped), since a leak is safe. Section 8 asks the coordinator to confirm the change
from "refuse and continue" to "trap".

The `_z_rc_*` doors keep zenoh-pico's observable behaviour (`src/collections/refcount.c` @
`if (_z_atomic_size_fetch_add(&c->_strong_cnt, 1, _z_memory_order_relaxed) >= _Z_RC_MAX_COUNT)`):
the preset's contract is pico's. They call the kernel's `raw` face, which states pico's lazy bound
as its own policy, so the policy is written once and named, not repeated.

### 3.4 What stays outside, and its rule

- **door**: the C ABI crates keep their unsafe, which is the ABI itself. Their counts move onto
  `raw` (OK-3b); their pointer reads keep the door helpers they have (`SizedIn`, `SizedOut`).
- **platform** and **hardware**: system calls and registers. A descriptor or a handle whose drop
  closes it (`Socket`, `FdWake`) is made from the call's success alone, which the eager-shape gate
  refuses lexically; they do not move into the kernel, which holds no system call.
- **lock**: `wz-host-sync` keeps the lock word, its condition and the model checker (layer `sys`,
  already model-checked, `docs/design/d6-one-lock.md`); the inventory names it a kernel member,
  so its unsafe is held to the kernel's lints and verifiers (OK-6).
- **heap**: `wz-heap`'s block allocator is a kernel member by the same reading; it moves no code.
- every other crate: `#![forbid(unsafe_code)]` where it has no `unsafe` today (64 crates, OK-5),
  and a count ratchet where it has some.

## 4. Invariants and what keeps each (c)

| # | invariant | kept by |
|---|---|---|
| I1 | the count equals the number of live `Owed` of it | type (3.2: `Owed` affine, private constructor); Kani: for every sequence of `first`, `another`, `retain_live`, drop and `into_raw`/`from_raw` up to length 8 over 3 holders, the word equals the model's live set; the exhaustive enumeration below; the fix's seeded test (64 seeds of 256 steps) kept |
| I2 | no holder exists on a path where no count was taken | type (a holder carries an `Owed`, made by `Count` alone); a `compile_fail` doctest per holder type that writes the `then_some` shape |
| I3 | a count is never given back below zero; reached, the program ends | OK-1: unreachable by type, Kani proves it over every sequence without `from_raw`; OK-2: `fatal::trap` in the release; a test under `std` that `from_raw` twice aborts (in a child process) |
| I4 | the last release runs `last` exactly once, and after every holder's use | the model checker (`wz-host-sync` `model`, C11 release/acquire): two and three holders releasing on threads, `last` counted, a holder's write read in `last`; Kani: once per sequence |
| I5 | a count that reached 0 stays 0 (no resurrection by `retain_live`) | Kani over every sequence; the model checker over `retain_live` racing the last release |
| I6 | a count past `MOST_HOLDERS` saturates and is never freed | Kani with the word started near the bound |
| I7 | a claim excludes: one `Claim` of a flag at a time; a refused claim changes nothing | type (`Claim` private); Kani; the model checker over two claimers |
| I8 | a held value lies where its layout says (`VALUE_AT`), the pointer arithmetic is in bounds and keeps provenance | Miri under both Stacked and Tree Borrows with `-Zmiri-strict-provenance`; Kani's pointer checks |
| I9 | a `ZeroEmpty` type's zero bytes are a valid empty value | `zero_empty!` (field by field, compile time); the inventory gate refuses a hand-written impl |
| I10 | a lent place is lent to one borrower at a time, by its generation | `Lent<'a, T>` (OK-4a); Kani; Miri |
| I11 | every test of the kernel reads the invariant, not only the result | cargo-mutants scope `own-kernel` with a row of `missed = 0`: a mutant of `Count`, `Owed` or `Claim` that no test kills fails the lane (`mutation_ratchet_gate` refuses a row's `missed` that grows, so a row of 0 holds 0) |

The model-based test (I1, I5, I7) is deterministic and needs no new dependency: every sequence of
operations up to a bounded length over a small universe (three holders, a word started at 1, at 0
and near the bound) is enumerated, run against `Count` and against a reference model that is a set
of live tokens, and the two compared after every step (the small-scope hypothesis: Jackson,
"Software Abstractions", 2006). The fix's seeded test samples longer orders; the enumeration covers
every short one. The same enumerator drives the Kani harness, with `kani::any()` choices in place of
the loop, so the two read one specification.

Why each verifier and not one: Kani proves the sequential contract of every `unsafe fn` over every
input to a bound, but models no interleaving; the model checker searches interleavings and memory
orders, but only of the scenarios written; Miri judges the pointer and aliasing rules of the runs it
interprets, which neither of the others models; the type removes the defect class before any of
them runs; mutation testing measures whether the tests would notice a change, which is how a
result-only test (section 1) is found by machine.

On loom: the brief names loom for the interleavings. The tree already has a model checker of the
same school (`crates/wz-host-sync/src/model.rs`: CHESS with iterative context bounding, PCT
sampling, and the C11 store and fence semantics of CDSChecker and loom), behind the atomics alias the
kernel will use, so its scenarios run with no second implementation of the memory model. Its search
is bounded by `Bounds.preemptions` (2 by default); the kernel's scenarios are small enough to raise
it (three threads, a few steps each). loom 0.7.2 is in `Cargo.lock` already, as the model
dependency of the vendored SCE forge runtime (`cfg(loom)`), so adding it costs no supply; this note
proposes the house checker and asks the coordinator to rule (section 8).

## 5. Lanes and gates (d)

### 5.1 Placement

| lane / gate | what it runs | class, tier | key (what moves it) | estimate |
|---|---|---|---|---|
| `Kown` (new, `layer_kown_ownership_kernel`) | legs: `tests` (`cargo test -p wz-own`, the enumeration), `model` (the kernel's `model` feature, raised bound), `miri-sb` and `miri-tb` (the pinned nightly of `crates/wz-fuzz/rust-toolchain.toml`), `kani` (after OK-7), `mutants` (`WZ_CMUT_PART=own-kernel`) | E (the nightly, Kani and cargo-mutants are the machine's), presubmit once measured | `packages = [".:wz-own"]`: the kernel's sources, manifest and lock lines | tests 20-40 s, model 30-90 s, Miri 60-150 s each, Kani 2-10 min in parts of at most 300 s, mutants 60-200 s with 4 jobs [estimate] |
| `unsafe_inventory_gate` (wz-verify, Layer C0) | counts unsafe per crate, class and contract (`unsafe impl ZeroEmpty`, `unsafe impl CountLayout`, `Owed::from_raw` calls) against `deploy/unsafe_inventory.toml`; a crate of class `none` holding `unsafe` fails; a count above its row fails (ratchet); a crate of class `none` without `#![forbid(unsafe_code)]` fails | D, presubmit | `crates/**.rs`, the table | seconds |
| Vmiri (exists) | gains the units of the ownership crates that use the kernel (`kept` and the ports of OK-3) | E, postsubmit | as today | as today |
| Cmut (exists) | its `own-kernel` scope runs in `Kown` instead; the others as today | E, postsubmit | as today | as today |

A landing that changes the kernel moves the key of `Kown` and is judged by it before it lands; a
landing that does not inherits the kernel's verdict by digest (RFC 0001, `scripts/lib/lane_digest.py`),
so the cost is paid only where the trusted base changed. That is the point of a small kernel: the
expensive proofs read a few hundred lines and run rarely.

`Kown` is presubmit by the rule of `scripts/lib/lanes.toml` only once the median of its last five
measured runs is at most 300 s; until measured it is declared postsubmit with cadence `change`, and
OK-6 moves it once its parts are measured under the bound.

### 5.2 Kernel modules and test names

The kernel's unsafe code lies in `crates/wz-own/src/{count,owed,claim,lent,zero,raw,fatal}.rs`. Its
tests are named by module, so a lane, Vmiri or a filter names them by prefix: `count::`, `owed::`,
`claim::`, `lent::`, `zero::`, `raw::` (unit), `sequences::` (the enumeration), `interleavings::` (the
model checker's scenarios, under the kernel's `model` feature), `proofs::` (the Kani harnesses, `cfg(kani)`, run by
`cargo kani` alone).

### 5.3 What belongs to the gate-layer lane

The lexical gate that refuses the eager shape (`then_some`, `or`, `unwrap_or`, `ok_or`, `map_or`,
`get_or_insert` with an argument that constructs a `Drop` type) and the Vmiri scope drawn from the
inventory are the gate-layer lane's (coordinator's assignment). This note gives them their inputs:
the kernel's holder types are `wz_own::Owed`, `wz_own::Claim`, `wz_own::Lent` and every newtype over
them (`Shared`, `KeptHold`, `EngineHold`, `PlacedBatch`), none of which the shape can build once 3.2
lands; the inventory table (OK-5) lists the modules with `unsafe` per crate.

## 6. Tools on this machine and the fleet (e)

Read on 2026-12-17 with `rustup`, `ls` and `bx-provision <host> --tree <worktree>` (no `--apply`).
`bx-provision` reports the tools this tree declares (`bx.toml`, `[platform.linux.tools.*]`) and
nothing else, so a tool the tree does not declare is unknown on a fleet machine, not absent.

| tool | this workstation | fleet (pc2, pc4, pc6, hkl001) | supply |
|---|---|---|---|
| workspace compiler 1.100.0 (`rust-toolchain.toml`) | installed | `rust-pinned` ok on all four | none |
| Miri | the component `miri` with `rust-src` on `nightly-2026-06-07`, the nightly `crates/wz-fuzz/rust-toolchain.toml` pins | not declared: `scripts/verify.sh` installs the nightly and its components with `rustup` at run time | OK-6: declare the verification nightly with its components (`miri`, `rust-src`, `llvm-tools`) as a bx tool keyed to that file, so provisioning installs it before a run and the lane stops fetching |
| the model checker | in the tree (`wz-host-sync` `model`) | in the tree | none |
| loom | the crate 0.7.2 is in `Cargo.lock` | the same | none, if the coordinator chooses it (section 4) |
| Kani | absent: no `cargo-kani` on `PATH`, no Kani home | not declared, so unknown | OK-7: a pinned Kani release, an install script in the shape of `scripts/install-cargo-mutants.sh` (into the tool store, with its own toolchain and solver bundle), a `[platform.linux.tools.kani]` entry whose version file is in the tree, then `bx-provision --apply`; the vendored SCE already declares `cfg(kani)` in its `check-cfg` (`vendor/sce/Cargo.toml`), which the supply reads before choosing the release |
| cargo-mutants 27.1.0 (`deploy/mutation_ratchet.json`) | the installed binary answers 27.1.0, but `bx-provision .` reports it missing (its check and the binary disagree; to read before OK-6, not routed around) | ok on all four | none for the fleet |

pc4 also lacks the declared `cc` and `tlaps`, and this workstation `cc` and `shellcheck`, which no
lane of this note needs. hkl002 is kept off this repository by the registry; pc3 is draining; pc5
takes measurements only; pc3-win is the Windows host.

## 7. Size: the pico side, the wz bodies and the targets

### 7.1 zenoh-pico 1.10.2, read to the line

zenoh-pico has one counted holder, `_z_rc` (`src/collections/refcount.c`, 711 B in 13 bodies in the
case pico-client-coop-nostd [measured]); every other lifetime is the session lock's:

| body | source | bytes [measured] |
|---|---|---:|
| `_z_rc_init` | `refcount.c` @ `*cnt = z_malloc(sizeof(_z_inner_rc_t));` | 74 |
| `_z_rc_increase_strong` | `refcount.c` @ `if (_z_atomic_size_fetch_add(&c->_strong_cnt, 1, _z_memory_order_relaxed) >= _Z_RC_MAX_COUNT) {` | 45 |
| `_z_rc_increase_weak` | `refcount.c` @ `if (_z_atomic_size_fetch_add(&c->_weak_cnt, 1, _z_memory_order_relaxed) >= _Z_RC_MAX_COUNT) {` | 49 |
| `_z_rc_decrease_strong` | `refcount.c` @ `if (_z_atomic_size_fetch_sub(&c->_strong_cnt, 1, _z_memory_order_release) > 1) {` | 65 |
| `_z_rc_decrease_weak` | `refcount.c` @ `if (_z_atomic_size_fetch_sub(&c->_weak_cnt, 1, _z_memory_order_release) > 1) {` | 80 |
| `_z_rc_weak_upgrade` | `refcount.c` @ `while ((prev != 0) && (prev < _Z_RC_MAX_COUNT)) {` | 111 |
| `_z_rc_weak_count`, `_z_rc_strong_count` | `refcount.c` | 83, 19 |

Pico checks the top lazily and the bottom not at all; it has no typed holder, so its holders are the
C structs that store the pointer and the discipline is the programmer's.

### 7.2 wz's count bodies [measured, before the preset-wire fix]

| body | pico-client-coop-nostd | pico-api-coop-nostd |
|---|---:|---:|
| `kept::place_head` | 43 | 43 |
| `kept::end_placed` | 20 | 20 |
| `Shared::clone` | 18 | 18 |
| `Kept::retain` | 14 | 14 |
| `Kept::retain_live` | not linked | 43 |
| `Shared::last_placed` (four types, 12 each) | 48 | 48 |
| `Kept::release` | 10 | 10 |
| `kept::give_back` | 10 | 10 |
| `Shared::drop` | 9 | 9 |
| `kept::free_boxed` | 5 | 5 |
| `column::release` and `ColumnHold::drop` | not linked | 29 + 5 |
| `lodge` drop, `lodge::free_box` | not linked | 34 + 5 |
| sum | 177 | 293 |
| the doors `_z_rc_*` (`wz_capi_pico::handlers`, door area) | 329 in 17 bodies | the same bodies |

The fix's compare-and-swap release is larger than the 10 B `fetch_sub` body; its measured delta is
the fix's own, recorded by its item. The images pdef and ship were not read for this note; OK-1's tip
reads all four with `scripts/size-verdict.sh`.

### 7.3 Targets per case, and what each step deletes

The replacement's purpose is correctness; its size rule is the structural replacement's: each step
lands when its tests are green, its deltas recorded in its row, and the finished replacement is
judged. Targets for the finished replacement [estimate]:

- pico-client-coop-nostd: the count bodies at most 177 + 8 B (the trap and its branch in the one
  release body), no other growth;
- pico-api-coop-nostd: at most 293 - 30 B: `column` and `lodge` give their counts to the one
  release body, saving their own bodies' bytes beyond the call;
- RAM: no count grows (the word keeps its width, `Count<u32>` where a `u32` counts today; the claim
  is the byte `TransmitPlace` holds now; an `Owed` is the one pointer a holder holds now);
- the doors: unchanged in behaviour; their bodies call `raw` and may shrink.

| step | what | sections | deletes (wz bodies) | estimate, bytes removed |
|---|---|---|---|---|
| OK-1 | the crate, `DynCount`, `Owed`, `ClaimFlag`/`Claim`, `fatal`; `kept.rs` holders over `Owed` (no `Drop` of their own) so the release's refusal at 0 is unreachable by type; `TransmitPlace` over `Claim`; the `compile_fail` tests of I2; the enumeration of I1/I5/I7; the model scenarios of I4 | 3.1, 3.2, 3.3 | `Kept::retain`, `Kept::retain_live`, `Kept::release` (moved into `DynCount`), `impl Drop for Shared`, `Shared::from_counted`, `impl Drop for KeptHold`, `impl Drop for PlacedBatch`, `TransmitPlace::claim`'s `Cell` flag | -16 to 16 |
| OK-2 | the release back to one `fetch_sub`, its unreachable `before == 0` the trap; its abort test | 3.3 | the release's compare-and-swap loop and its `debug_assert_ne!` | 0 to 16 |
| OK-3a | `ColumnHold`, lodge strong/weak, `kernel_holds`, `joined_links` and deliveries `active` onto `Count`/`Owed` | 2.3 | `column::release`, `ColumnHold::another`, `impl Drop for ColumnHold`, `lodge::own_hold`, `lodge::own_hold_if_standing`, `lodge::own_let_go`, `lodge::own_keep`, `lodge::own_release_place`, `release_kernel` | 0 to 60 |
| OK-3b | the pico counts: `SharedLast`, payload `refs`, reply `Holders`, query `copies` onto `Owed`; the `_z_rc_*` doors onto `raw` | 2.3, 3.3 | `SharedLast::clone`, `impl Drop for SharedLast`, the payload block's `share` count, `Holders::hold_once_more`, `Holders::let_go_once`, the query's `hold_once_more` and `let_go_once` | -20 to 60 |
| OK-3c | the rest of 2.3: `TimeBaseHold`, `RowHold`, the linkstate fan, `Session`'s `strong_counter`, posted `owed` | 2.3 | `impl Clone for TimeBaseHold`, `impl Drop for TimeBaseHold`, the `hold` count of `row_link`, `holder_ended`, the `strong_counter` of `Session::drop` | 0 to 40 |
| OK-4a | `Lent<'a, T>`: the arena's lending (`slot_map` pins, `row_pool` places, `byte_cells` claims, `link_cells` give-backs, `object_slot::Lender`) | 3.1 | the hand-written lend and give-back flags of those modules, listed body by body in a section of this note written before its code | -40 to 150 |
| OK-4b | `ZeroEmpty` and `zero_empty!` into the kernel; every hand-written impl replaced | 2.4 | the hand-written `unsafe impl ZeroEmpty` lines (about 70) | 0 |
| OK-5 | `deploy/unsafe_inventory.toml` and `unsafe_inventory_gate`; `#![forbid(unsafe_code)]` in the 64 crates with none | 2.1, 5.1 | none | no image |
| OK-6 | lane `Kown` (tests, model, Miri SB/TB, mutants), the verification nightly as a bx tool, the `own-kernel` mutation scope at `missed = 0`; `wz-host-sync` and `wz-heap` under the kernel's lints | 4, 5, 6 | none | no image |
| OK-7 | Kani supplied and pinned; the `proofs::` harnesses of I1, I3, I5, I6, I7, I10 and the contracts of every `unsafe fn` of the kernel; the `kani` leg of `Kown` | 4, 6 | none | no image |

OK-1 is built on the preset-wire fix once it lands: the fix and the step change the same lines, and
the step makes the fixed form the only one that compiles. OK-3a..c and OK-4a are independent of
each other after OK-1; OK-4b follows the `zero_empty!` branch's landing; OK-5 may land at any point
and freezes the counts it finds; OK-6 follows OK-1; OK-7 follows OK-6. The steps with no image
(OK-5..7) have no register row: the register is the size work's, and they move no byte.

Completion (the judgement of the finished replacement): no count protocol of 2.3 is written outside
`wz-own` (the inventory gate's `CountLayout` and `from_raw` counts are the only ones, each named);
no old body stands beside its new one; the targets of this section hold; no RAM grows; and `Kown` is
green with every leg, presubmit.

## 8. For the coordinator to rule

1. loom or the house model checker for the interleavings (section 4): this note proposes the house
   checker, one model of the memory order in the tree.
2. At 0, the fix refuses and continues (a release build does nothing). This note proposes, once OK-1
   makes it unreachable by type, to trap instead (3.3), keeping saturation at the top
   (`refcount_t`) rather than aborting at both ends (`Arc`).
3. The `_z_rc_*` doors keep pico's lazy bound (the preset's contract) and gain no trap.
