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
`no_std`, no allocator, no feature, no dependency but `portable-atomic` where the target has no native
atomics and, for its own tests under `cfg(loom)`, loom (a dev-dependency, so no other workspace's
lock file carries it). Every atomic of the kernel goes through one module, `sync`, which is
`core`'s (or the polyfill's) in every build and loom's in a test build with `--cfg loom`: the
interleavings loom searches are those of the code that ships, not of a copy (coordinator's ruling,
section 8). A crate and not a module of `wz-runtime-coop`, because the
counts of section 2.3 lie in crates below the runtime (`wz-session-core` at rank 3, `wz-capi-port`
and `wz-node-time` at rank 4) and beside it, and because a crate is the unit every verifier of
section 4 is pointed at: Kani, Miri, loom, cargo-mutants and the inventory gate each
take one package. `cfg(loom)` is declared to the compiler by the crate's build script, so the
workspace's denied warnings accept it.

The kernel states `#![no_std]`, `#![deny(unsafe_op_in_unsafe_fn)]`, and the clippy lints
`undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block` and `missing_safety_doc` at deny. Its
modules, each the owner of one contract:

| module | owns | public face |
|---|---|---|
| `sync` | the atomics and fences, the one place they are named | crate-private: `core`'s, the polyfill's, or loom's under `cfg(loom)`; from OK-8 also the word and the fence pair of a place lock's hand-off |
| `place` | `PlaceLock<K, T>` and the hand-off word beside it (OK-8, once the read-life lane's L5 lands): a try lock whose taker, finding it held, leaves bits of what it would have done to the holder, which carries them out as it lets go and looks at the word again after | public; the only definition, as `Under`'s |
| `count` | a count of holders: its word, retain, retain while live, release, the last run | `DynCount` (the word and its `last` function, for holders that keep only the count's place: `Kept` today, from OK-1), `MOST_HOLDERS`; `Count<W>` (W the word's width, `usize` or `u32`, so no count grows) when OK-3 ports the first protocol whose last is static |
| `owed` | the evidence that one count was taken and is owed back | `Owed<L>`, `unsafe trait CountLayout` |
| `claim` | a place one holder has at a time | `ClaimCell<T>`, `Claim<'a, T>` |
| `lent` | a place of an arena lent once, by its generation | `Lent<'a, T>`, `LendSlot` (step OK-4a) |
| `zero` | the all-zero-valid promise | `unsafe trait ZeroEmpty`, `zero_empty!` (step OK-4b) |
| `raw` | the counts a C program holds by pointer, which no Rust type can carry | `unsafe fn retain_raw`, `release_raw`, `upgrade_raw` (the doors' face) |
| `fatal` | the end of the program for a broken invariant (OK-2): one faulting instruction per architecture, or Windows' fast fail; an architecture it names none for does not build | `fn trap() -> !` |

### 3.2 The evidence token (typestate)

The single rule: **a value whose drop gives something back is made only from the evidence that it
was taken.** The evidence is a type only the kernel constructs.

```rust
/// One count of the value at its place, owed back: given back by its drop, or carried by the
/// holder made from it. Made by a take that succeeded, or handed over by a caller that states it
/// holds one; nothing makes one on a path where no count was taken.
#[must_use = "a count taken and not kept is given back at once"]
pub struct Owed<L: CountLayout> {
    at: NonNull<L::Target>, // private: no struct literal outside the kernel
    layout: PhantomData<fn() -> L>,
}

/// Where a held value's count lies, read from the value's place.
/// # Safety
/// For every value an `Owed` of this layout is made for, `count(at)` is the place of its
/// `DynCount`, which stands while a count of it is held.
pub unsafe trait CountLayout {
    type Target;
    fn count(at: NonNull<Self::Target>) -> NonNull<DynCount>;
}

impl<L: CountLayout> Owed<L> {
    /// The count the caller holds, taken over: the first of a value just made (`DynCount::new`),
    /// or one handed out with its pointer (`into_raw`).
    /// # Safety: one count of `at` is the caller's, handed over once.
    pub const unsafe fn from_raw(at: NonNull<L::Target>) -> Self;
    /// Another count, taken while some holder keeps one (a place that names the value by pointer).
    /// # Safety: a count of `at` is held for the length of the call.
    pub unsafe fn another_of(at: NonNull<L::Target>) -> Self;
    /// A count while a holder is left; `None`, and nothing taken, at 0.
    /// # Safety: the count's place stands.
    pub unsafe fn retain_live(at: NonNull<L::Target>) -> Option<Self>;
    pub const fn at(&self) -> NonNull<L::Target>;
    pub fn into_raw(self) -> NonNull<L::Target>;
    pub fn holders(&self) -> usize;
}
impl<L: CountLayout> Clone for Owed<L> { /* DynCount::retain, saturating at MOST_HOLDERS */ }
impl<L: CountLayout> Drop for Owed<L> { /* DynCount::release; `last` on 1 */ }
// Sent and shared as an Arc<T> is: where L::Target is Send + Sync.
```

The `last` of a count is the word's own function pointer (`DynCount`), so the layout trait states
only where the word lies; a protocol whose last is static (OK-3) gets `Count<W>` and a layout trait
of its own when it is ported, not before.

A holder is a newtype over `Owed` and has no `Drop` of its own:
`pub struct Shared<T>(Owed<HeldAt<T>>)`, `pub struct EngineHold<E>(Shared<E>)`. So:

- the refused path of `retain_live` holds no `Owed` and cannot make a holder: `then_some(Shared(..))`
  does not compile without an `Owed` in scope, and the only one is inside the `Some` the caller
  maps (`Owed::retain_live(at).map(Shared)`); the one `if taken` left is the kernel's own, in
  `Owed::retain_live`, under its tests and loom;
- a holder's drop is the `Owed`'s, so a holder gives back exactly the count it was made from;
- `count = number of live Owed` holds by construction, `Owed` being affine (moved, never copied):
  every increment produces one `Owed`, every `Owed` is dropped once.

The trusted surface that remains is `Owed::from_raw` and `Owed::another_of` (two `unsafe fn`, the
places a raw pointer re-enters the typed world; a holder of the runtime calls them as
`KeptHold::of` and `KeptHold::another_of`) and the `CountLayout` implementations (one per layout:
`HeldAt<T>` of `kept.rs`, `DynCount` itself, and one per protocol of 2.3 ported in OK-3). The
inventory gate holds the number of `unsafe impl CountLayout` and of those calls outside the kernel
(OK-5).

The claim is the same rule over a place:

```rust
pub struct ClaimCell<T> { taken: AtomicBool, value: UnsafeCell<T> } // Sync where T: Send
pub struct Claim<'a, T> { cell: &'a ClaimCell<T>, value: PhantomData<&'a mut T> } // private
impl<T> ClaimCell<T> { pub fn try_claim(&self) -> Option<Claim<'_, T>>; } // swap(true, Acquire)
impl<T> Deref, DerefMut for Claim<'_, T> { /* the value */ }
impl<T> Drop for Claim<'_, T> { /* store(false, Release) */ }
```

`TransmitPlace` is a `ClaimCell` of its bytes and `PlacedBatch` a `Claim` of them: a refused claim
holds no `Claim`, the place is freed by nobody but the holder that took it, and the batch's bytes are
reached through the claim with no `unsafe` left in the session crate. The claim is one pointer, as
the handle was; its flag is an atomic exchange where the place's `Cell` was set under a critical
section.

A child that lies in its parent's places and reads the parent (an advanced publisher or subscriber in
the engine's arena) does not count it: a count would make a cycle the parent's last holder never
reaches. Its reference is the kernel's `Under<T>`: one pointer, `Copy`, no count, read as `&T`,
made by `unsafe fn Under::of(parent: NonNull<T>)`, whose contract is I12 (the parent's last holder
retires every child holding one before the parent's value goes). A parent says how by the kernel's
`RetiresFirst::retire_children(&self)`, which `kept`'s retiring-first placements
(`Shared::placed_retiring_first`, `SharedClaim::placed_retiring_first`, `in_place_retiring_first`)
run at no holder left, through a shared reference, before the value is dropped where it lies. It is not `Lent` (OK-4a), which
lends a place of an arena once, by its generation. No second definition of that reference stands
outside the kernel; a lane that needs one takes it from here (coordinator's assignment).

### 3.3 The release's refusal at 0 becomes unreachable, then a trap

Since the fix, `Kept::release` is a compare-and-swap of `checked_sub(1)`: a release on 0 leaves the
word and is refused (a test build stops on `debug_assert_ne!`, a release build does nothing). That
branch is the run-time guard of a broken invariant: some code gave back a count it did not hold.

OK-1 makes the branch unreachable by type: every release is the drop of an `Owed`, and every
`Owed` is one increment (3.2), so a release on 0 needs `Owed::from_raw` misused or a `raw` door
misused, the two places the inventory gate counts. The Kani proof of I3 states it: over every
sequence of kernel operations without `from_raw`, the refusal is never reached.

OK-2 then says in the code what the type shows, and only after OK-1 has landed (coordinator's
ruling, section 8): a branch that cannot be reached is not a case to tolerate. Reached, the kernel
is broken and some holder's value is gone or about to be, and there is no safe way on. So the
compare-and-swap loop returns to one `fetch_sub` (smaller: one locked exchange where the loop holds a
load, a compare and a retry), and its `before == 0` calls `fatal::trap()`. A `fetch_sub` on 0
writes the wrapped word before the trap, which is harmless because nothing runs after it. This is
`Arc`'s answer to its broken invariant at the top (it aborts past `isize::MAX`) applied to the
bottom; the kernel keeps wz's saturation at the top (`MOST_HOLDERS`, the Linux `refcount_t`
policy: a count past the bound is leaked, never wrapped), since a leak is safe.

The trap's conditions, as ruled:

- **not a panic.** No unwinding, no formatting, no string: one instruction the processor faults on,
  in every build (the kernel has no `std` face, and a hosted process ends by the same fault, `SIGILL`
  on a Unix host), written with `asm!` because `core::intrinsics::abort` is unstable
  (`udf` on Arm, `ud2` on x86, `unimp` on RISC-V, wasm's `unreachable`; on Windows the fast fail,
  `int 0x29` or Arm64's `brk #0xf003` with `FAST_FAIL_FATAL_APP_EXIT`, which nothing in the process
  intercepts). A panic would unwind in a `std` build and run the drops of
  values whose counts are already wrong, and would put a panic path where the no-panic gate (P6)
  reads none.
- **one fatal statement in the repository.** The process-ending statements that stand today
  (`wz-cdylib-runtime`'s `abort`, the end of a panic of the C library; `wz-runtime-posix`'s
  `abort_after_panic`; `wz-platform`'s end of a session lock taken again while unwinding, in a
  test build; `wz-capi-pico`'s end on a host with no readable entropy) move onto `fatal::trap` in
  OK-5, so the program ends by one body, and `unsafe_inventory_gate` holds its location: a
  process-ending statement (`abort()`, `process::abort`, a trap instruction) anywhere else outside a
  test fails the gate.
- **after the type.** OK-2 lands only on top of OK-1: the trap replaces the guard once the kernel's
  types make the guard's branch unreachable, never as the guard.

The `_z_rc_*` doors keep zenoh-pico's observable behaviour (`src/collections/refcount.c` @
`if (_z_atomic_size_fetch_add(&c->_strong_cnt, 1, _z_memory_order_relaxed) >= _Z_RC_MAX_COUNT)`):
the preset's contract is pico's, and the doors keep pico's lazy bound and gain no trap (coordinator's
ruling, section 8: the promise layer). They call the kernel's `raw` face, which states pico's lazy
bound as its own policy, so the policy is written once and named, not repeated.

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
| I3 | a count is never given back below zero; reached, the program ends | OK-1: unreachable by type, Kani proves it over every sequence without `from_raw` and `another_of`; OK-2: the release is one `fetch_sub` whose `0` calls `fatal::trap`, held by `count::tests::a_release_at_no_holder_ends_the_program` and `fatal::tests::the_trap_ends_its_process_by_a_fault_not_a_panic`, each run again as a child process of the test binary and read as ended by the fault (`SIGILL` on a Unix host, the fast-fail status on Windows), neither a pass nor a panic's exit |
| I4 | the last release runs `last` exactly once, and after every holder's use | loom (`interleavings::the_last_of_two_holders_reads_both_and_ends_the_value_once`): two holders write cells loom tracks and release on two threads; the last reads both, so a release order too weak is a race loom reports; Kani: once per sequence |
| I5 | a count that reached 0 stays 0 (no resurrection by `retain_live`) | the enumeration; Kani over every sequence; loom over `retain_live` racing the last release (`interleavings::a_reach_racing_the_last_release_never_holds_an_ended_value`) |
| I6 | a count past `MOST_HOLDERS` saturates and is never freed | Kani with the word started near the bound |
| I7 | a claim excludes: one `Claim` of a place at a time; a refused claim changes nothing | type (`Claim` private); the enumeration; Kani; loom over two claimers writing the claimed value (`interleavings::two_takes_of_a_place_never_hold_it_together`) |
| I8 | a held value lies where its layout says (`VALUE_AT`), the pointer arithmetic is in bounds and keeps provenance | Miri under both Stacked and Tree Borrows with `-Zmiri-strict-provenance`; Kani's pointer checks |
| I9 | a `ZeroEmpty` type's zero bytes are a valid empty value | `zero_empty!` (field by field, compile time); the inventory gate refuses a hand-written impl |
| I10 | a lent place is lent to one borrower at a time, by its generation | `Lent<'a, T>` (OK-4a); Kani; Miri |
| I12 | before the engine's value is dropped, its last holder's run retires its children through a shared reference to it: the objects of the session's arena places (an advanced publisher, an advanced subscriber, the keys and answers their caches keep, and the like) are retired while the engine stands whole, and at that point the count is 0, so no door can take a hold of it; a child reads its parent through `wz_own::Under` and does not count it, so no count cycle keeps the engine, no `Under` outlives its parent, and a block outside holds the engine weakly, only to tell whether it is gone. The walk runs in the last holder's run (`kept::Shared::placed_retiring_first`, `SharedClaim::in_place_retiring_first`, the parent's `wz_own::RetiresFirst`), not in the engine's own drop: a child's read through its `Under` inside a drop that holds `&mut self` reads past a unique reference the drop holds, undefined under Stacked and Tree Borrows alike | structure: the retiring walk is the one body a close runs to let a listener go, so the last holder's run and a close retire the same children in the same order; `Under::of` is `unsafe` with this row as its contract, and the inventory gate counts its calls; `kept::tests::a_placed_parent_retires_its_child_at_no_holder_before_it_is_dropped` and `kept::tests::a_parent_claimed_in_a_field_retires_its_child_before_it_is_dropped` (the child first, a reach refused while it retires), run under Miri with Stacked and with Tree Borrows (Vmiri's `kept` unit), with the engine's own tests (a last holder's run with every kind of child placed); loom's `interleavings::a_reach_racing_a_parent_that_retires_its_child_never_reads_a_retired_child` (a reach that holds reads before the walk, none is taken once it began). Not Kani: the walk runs over the engine's whole state, past any bound a harness holds; the kernel's part of it, a reach refused once the last count is given back, is I5 |
| I13 | a change left to a held place is never left with neither to make it: the taker that finds the place held writes its bits to the word and tries again after a `SeqCst` fence, and the holder lets go, fences and looks at the word, so one of the two sees the other and carries the bits out; in particular a holder of an empty place (`Placed::Gone(Some(reader))`, held for an instant by a send) that lets go wakes the placing's reader the tell bit names, so a placing that found the place held is never left asleep (the read-life note, 4.1) | the runtime's own search (`faces::tests::searches`, every schedule of two threads, the placing's try against the send's let go); loom from OK-8: `interleavings::a_bit_left_to_a_held_place_is_made_by_its_holder_or_its_taker`, once for each bit of the word (close, let go, tell), and `interleavings::a_holder_of_an_empty_place_wakes_the_placing_as_it_lets_go`. The pattern is a store buffering pair ordered by two `SeqCst` fences; loom's model of `SeqCst` is to be read before the scenario is trusted (a model weaker than C11's `SeqCst` fences reports the schedule in which neither sees the other, a false red; one stronger hides a missing fence, a false green), and the mutation of either fence to `AcqRel` must turn the scenario red, which is its own check |
| I14 | parts owed to a joined face's held place are paid, and nothing is placed on their row before (the read-life note, 4.2, step L7a): the read only tries the place of the joined face K; finding it held, the lost link's row X keeps its parts owed (`DirectFace::left = Left::JoinedOwed`), the table's first row sets `FaceMarks::owes_parts`, and a tell is left on K's place (`FaceSite::tell_reader_or_next`); the session's entry pays by a try again (`Session::pay_owed_parts`), and a placing to an owing row tries the payment first and otherwise waits for K's tell (`Session::begin_handshake`) | the sim tests of `tests/multilink_join.rs` (`a_joined_link_lost_under_its_faces_held_place_owes_its_parts_and_its_row_places_after`, `parts_owed_to_the_place_of_a_face_that_went_with_them_are_paid_by_the_places_tell`), which hold (a) and (b) below; loom from OK-8, over the hand-off of I13 with the owed mark beside it: (a) K's place held, X lost, the place let go: the parts come back, and no placing lands on X before (`interleavings::parts_owed_to_a_held_place_come_back_before_their_row_is_placed`); (b) X lost in the same look that ends K: the parts are never left owed for good (`interleavings::parts_owed_to_a_face_that_ends_in_the_same_look_are_paid`); (c) a placing that enters an owing row by a dial again (row 0) or by a take drops no part before they come back (`interleavings::a_placing_into_an_owing_row_drops_no_owed_part`) |
| I15 | a read that finds the session's send lock held is never left asleep, and an answer owed to a held face's place goes out once, after the answers before it (the read-life note, 4.3, step L7b, the `wz_send_lock` form): the read only tries the lock; failing, it sets the tell bit of the dial row's `FaceMarks`, fences (`SeqCst`) and tries once more, clearing the bit and going on if it takes the lock, and returns otherwise; the owner, as its `SendHeld` drops, lets the lock go, fences (`SeqCst`), loads the bit and, set, swaps it to 0 and wakes the reader. The pattern is I13's store buffering pair: the fence on the read's side between its set and its second try is what keeps both from missing the other, since a try that fails is a plain load an RMW before it does not order. The word's other writes (`set_kind`, `set_rests`, `set_owes_parts`, made under the session's lock) are read-modify-writes too, so none erases a tell bit a read set beside them (a lost update, which a load and a store would allow) | loom from OK-8: `interleavings::a_read_that_finds_the_send_lock_held_wakes_or_takes_it` (the let go and the bit's set in every order: the reader is woken or takes the lock itself), `interleavings::an_answer_owed_to_a_held_place_goes_out_once_in_order` (the owed answer against the place's let go: sent once, after the answers before it), with a write of another bit of the word under the session's lock racing the read's set, whose bit must survive it; each fence mutated to `AcqRel` must turn its scenario red, the read's as the owner's |
| I16 | the refused finals a held place owes (`owed.rs`'s `OwesMark`, a ring of `REFUSED_FINALS` = 4 slots, many reads producing, the place's holder consuming; step L7b) are each read once, in the order their slots were taken, never before their slot is written, and a full ring counts what it drops (`DROPS`). The producer takes a slot by one CAS that moves `tail` and sets `FINAL`, writes the slot, then sets the slot's ready bit (`fetch_or`, Release); the holder reads ready with Acquire (`first_refused`) and pops by one CAS that clears ready and moves `head`, clearing `FINAL` when the ring empties (`pop_refused`). Two conditions the order needs: `head`, `tail`, the ready bits and `FINAL` are one word, so the pop's clear of `FINAL` and a producer's take are one total order (in two words a pop that saw the ring empty clears a `FINAL` a take set after, and `FINAL == (head != tail)` breaks with a final stranded); and a producer leaves its tell to the place (I13) after its ready bit, not after its take, so a holder that looked between the two and stopped is looked after again | loom from OK-8, two reads and one holder: `interleavings::each_refused_final_is_read_once_in_the_order_its_slot_was_taken`, `interleavings::a_refused_final_is_never_read_before_its_slot_is_written`, `interleavings::the_final_mark_is_set_exactly_while_a_final_is_owed` (`FINAL == (head != tail)` after every step), `interleavings::a_full_ring_counts_the_final_it_drops`; and `interleavings::a_final_made_ready_after_the_holder_looked_is_not_stranded` |
| I17 | no lost wake of a row's read (the read-life note, 5.1, W2): every write of an item of the row that a read did not see before it slept is followed by a wake that ends that sleep. The writer writes, then wakes or tells (a placing: `SiteFacts::tell_wait`'s seqlock write, then `arm_pump(0)`; a write: `tell_written`'s wake of the reader; a sort: `tell_sorted`, then `wake_reader_of`); the read sets its wait, reads the items once more, and only then sleeps. While the wait is set under the session's lock (step (a)1) the lock orders the two; once it is set without the lock (step (a)2) it is I13's store buffering pair again: the writer's write and its look at the wait, and the read's set of the wait and its second read, each need a `SeqCst` fence between them (or a writer that always wakes, which needs no fence only where its wake is a read-modify-write of the wait's own word and the read sets its wait by a read-modify-write of that word too, AcqRel, as `AtomicWaker`'s register and wake are: two read-modify-writes of one word are one total order, so either the wake finds the wait or the read's set reads after the write; a wake that only loads the wait is the same pair again and is lost), since a seqlock's write and a wait's set are each a store a later load on the same thread may pass | from (a)2, loom from OK-8, one writer of each kind and one read: `interleavings::a_write_the_read_did_not_see_before_it_slept_wakes_it`, run once for a placing, a write and a sort; each fence mutated to `AcqRel`, the writer's as the read's, must turn it red. Until (a)2 the session's lock keeps it, and the scenario is not owed. Where it applies first, step (a)2B's seat: one writer, the seat's holder; the session's due in one word (`SessionDue`); a row's facts behind a seqlock, whose second read is the seqlock's whole read (sequence, items, sequence). Which of the two each writer keeps, the fence pair or a read-modify-write of one word, is the I17 column of the read-life note's 5.1 table, and the scenario runs one writer of each row of it |
| I11 | every test of the kernel reads the invariant, not only the result | cargo-mutants scope `own-kernel` with a row of `missed = 0`: a mutant of `Count`, `Owed` or `Claim` that no test kills fails the lane (`mutation_ratchet_gate` refuses a row's `missed` that grows, so a row of 0 holds 0) |

The model-based test (I1, I5, I7) is deterministic and needs no new dependency: every sequence of
operations up to a bounded length over a small universe (three holders, a word started at 1, at 0
and near the bound) is enumerated, run against `Count` and against a reference model that is a set
of live tokens, and the two compared after every step (the small-scope hypothesis: Jackson,
"Software Abstractions", 2006). The fix's seeded test samples longer orders; the enumeration covers
every short one. The same enumerator drives the Kani harness, with `kani::any()` choices in place of
the loop, so the two read one specification.

Why each verifier and not one (coordinator's ruling, section 8: each its own share): Kani proves the
sequential contract of every `unsafe fn` and the bounded states of every sequence of operations,
but models no interleaving; loom proves the atomic orders, searching every interleaving of the
scenarios written under the C11 memory model, with a cell it tracks standing for each holder's use
of the value; Miri judges undefined behaviour, the pointer and aliasing rules of the runs it
interprets, which neither of the others models; the type removes the defect class before any of them
runs; mutation testing measures whether the tests would notice a change, which is how a result-only
test (section 1) is found by machine.

loom, not the house model checker of `wz-host-sync`: a test build with `--cfg loom` makes every
atomic of the kernel loom's through the one `sync` module, so the searched code is the shipped
code; loom 0.7.2 is in the workspace lock already. The house checker keeps its own share, the locks
and condition variables of `wz-host-sync` and the scenarios of the runtime's `model` feature; the
counts of `kept` leave its scenarios, which now see the kernel's `core` atomics as plain accesses,
and are searched by loom instead.

## 5. Lanes and gates (d)

### 5.1 Placement

| lane / gate | what it runs | class, tier | key (what moves it) | estimate |
|---|---|---|---|---|
| `Kown` (new, `layer_kown_ownership_kernel`) | legs: `tests` (`cargo test -p wz-own`, the enumeration), `loom` (`RUSTFLAGS="--cfg loom" cargo test -p wz-own --release interleavings`, in a target directory of its own), `miri-sb` and `miri-tb` (the pinned nightly of `crates/wz-fuzz/rust-toolchain.toml`), `kani` (after OK-7), `mutants` (`WZ_CMUT_PART=own-kernel`) | E (the nightly, Kani and cargo-mutants are the machine's), presubmit once measured | `packages = [".:wz-own"]`: the kernel's sources, manifest and lock lines | tests 20-40 s, loom 30-90 s, Miri 60-150 s each, Kani 2-10 min in parts of at most 300 s, mutants 60-200 s with 4 jobs [estimate] |
| `unsafe_inventory_gate` (wz-verify, Layer C0) | counts unsafe per crate, class and contract (`unsafe impl ZeroEmpty`, `unsafe impl CountLayout`, `Owed::from_raw` calls) against `deploy/unsafe_inventory.toml`; a crate of class `none` holding `unsafe` fails; a count above its row fails (ratchet); a crate of class `none` without `#![forbid(unsafe_code)]` fails | D, presubmit | `crates/**.rs`, the table | seconds |
| Vmiri (exists) | gains the units of the ownership crates that use the kernel (`kept`, its retiring-first tests of I12 among them, under Stacked and Tree Borrows, and the ports of OK-3) | E, postsubmit | as today | as today |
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
`claim::`, `under::`, `place::`, `lent::`, `zero::`, `raw::` (unit), `sequences::` (the enumeration), `interleavings::` (loom's
scenarios, `cfg(loom)`), `proofs::` (the Kani harnesses, `cfg(kani)`, run by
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
| loom (ruled, section 8) | the crate 0.7.2 is in `Cargo.lock`; the kernel names it as a dev-dependency under `cfg(loom)` | the same | none |
| Kani | absent: no `cargo-kani` on `PATH`, no Kani home | not declared, so unknown | OK-7a, a step of its own: the fleet declaration through `bx-provision` (the coordinator asks for the install at bx-00); then a pinned Kani release, an install script in the shape of `scripts/install-cargo-mutants.sh` (into the tool store, with its own toolchain and solver bundle), a `[platform.linux.tools.kani]` entry whose version file is in the tree, then `bx-provision --apply`; the vendored SCE already declares `cfg(kani)` in its `check-cfg` (`vendor/sce/Cargo.toml`), which the supply reads before choosing the release |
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
| OK-1 | the crate (`sync`, `count`'s `DynCount`, `owed`, `claim`, `under`), `kept.rs` holders over `Owed` (no `Drop` of their own) so the release's refusal at 0 is unreachable by type; `RuntimePlace`, the placed values and the task store's wakers holding `KeptHold`s; `TransmitPlace` over `ClaimCell`; the `compile_fail` tests of I2; the enumeration of I1/I5/I7; loom's scenarios of I4/I5/I7 | 3.1, 3.2, 3.3 | `Kept::retain`, `Kept::retain_live`, `Kept::release` (moved into `DynCount`), `impl Drop for Shared`, `impl Clone for Shared`'s count, `Shared::from_counted`, `impl Drop for KeptHold`, `impl Drop for PlacedBatch`, `TransmitPlace::claim`'s `Cell` flag and critical section, `kept::give_back`, the runtime's `AtomicUsize` alias and `TryUpdate` shim for the count | -16 to 16 |
| OK-2 | `fatal::trap` (3.3, its conditions as ruled); the release back to one `fetch_sub`, its unreachable `before == 0` the trap; its abort test; only on top of OK-1 | 3.3 | the release's compare-and-swap loop and its `debug_assert_ne!` | 0 to 16 |
| OK-3a | `ColumnHold`, lodge strong/weak, `kernel_holds`, `joined_links` and deliveries `active` onto `Count`/`Owed` | 2.3 | `column::release`, `ColumnHold::another`, `impl Drop for ColumnHold`, `lodge::own_hold`, `lodge::own_hold_if_standing`, `lodge::own_let_go`, `lodge::own_keep`, `lodge::own_release_place`, `release_kernel` | 0 to 60 |
| OK-3b | the pico counts: `SharedLast`, payload `refs`, reply `Holders`, query `copies` onto `Owed`; the `_z_rc_*` doors onto `raw` | 2.3, 3.3 | `SharedLast::clone`, `impl Drop for SharedLast`, the payload block's `share` count, `Holders::hold_once_more`, `Holders::let_go_once`, the query's `hold_once_more` and `let_go_once` | -20 to 60 |
| OK-3c | the rest of 2.3: `TimeBaseHold`, `RowHold`, the linkstate fan, `Session`'s `strong_counter`, posted `owed` | 2.3 | `impl Clone for TimeBaseHold`, `impl Drop for TimeBaseHold`, the `hold` count of `row_link`, `holder_ended`, the `strong_counter` of `Session::drop` | 0 to 40 |
| OK-4a | `Lent<'a, T>`: the arena's lending (`slot_map` pins, `row_pool` places, `byte_cells` claims, `link_cells` give-backs, `object_slot::Lender`) | 3.1 | the hand-written lend and give-back flags of those modules, listed body by body in a section of this note written before its code | -40 to 150 |
| OK-4b | `ZeroEmpty` and `zero_empty!` into the kernel; every hand-written impl replaced | 2.4 | the hand-written `unsafe impl ZeroEmpty` lines (about 70) | 0 |
| OK-5 | `deploy/unsafe_inventory.toml` and `unsafe_inventory_gate` (holding the one fatal statement's location, the `CountLayout` impls and the `from_raw`, `another_of` and `Under::of` calls); the repository's other process-ending statements moved onto `fatal::trap`; `#![forbid(unsafe_code)]` in the 64 crates with none | 2.1, 3.3, 5.1 | the process-ending bodies 3.3 lists | no image |
| OK-6 | lane `Kown` (tests, loom, Miri SB/TB, mutants), the verification nightly as a bx tool, the `own-kernel` mutation scope at `missed = 0`; `wz-host-sync` and `wz-heap` under the kernel's lints | 4, 5, 6 | none | no image |
| OK-7a | Kani supplied: the fleet declaration through `bx-provision` (a `[platform.linux.tools.kani]` entry and its version file, an install script in the shape of `scripts/install-cargo-mutants.sh`); the coordinator asks bx-00 for the install | 6 | none | no image |
| OK-7b | the `proofs::` harnesses of I1, I3, I5, I6, I7, I10 and the contracts of every `unsafe fn` of the kernel; the `kani` leg of `Kown` | 4 | none | no image |
| OK-8 | after L5 lands: `PlaceLock<K, T>` and `FaceSite`'s hand-off word (its `leave`, `after_let_go` and the `SeqCst` fence pair) move into the kernel's `place` module over its `sync`, so loom reaches them; `wz-runtime-coop` keeps the face's bits and what each makes; the loom scenarios of I13, of I14 once L7a lands and of I15 and I16 once L7b lands and of I17 once the read sets its wait without the lock | 3.1, 4 | the copy in `wz-runtime-coop`'s `sync.rs` and `faces.rs` (moved, not duplicated) | 0 (a move) |

OK-1 is built on the preset-wire fix once it lands: the fix and the step change the same lines, and
the step makes the fixed form the only one that compiles. OK-3a..c and OK-4a are independent of
each other after OK-1; OK-4b follows the `zero_empty!` branch's landing; OK-5 may land at any point
and freezes the counts it finds; OK-6 follows OK-1; OK-7a may go at any point, OK-7b follows OK-6 and OK-7a; OK-8 follows OK-1 and the read-life lane's L5; its I14 scenarios follow L7a, its I15 and I16 scenarios L7b, its I17 scenario the read-life step (a)2. The steps with no image
(OK-5..7b) have no register row: the register is the size work's, and they move no byte.

Completion (the judgement of the finished replacement): no count protocol of 2.3 is written outside
`wz-own` (the inventory gate's `CountLayout` and `from_raw` counts are the only ones, each named);
no old body stands beside its new one; the targets of this section hold; no RAM grows; and `Kown` is
green with every leg, presubmit.

## 8. The coordinator's rulings (2026-12-17)

1. loom, not the house model checker: a `sync` module of the kernel becomes loom's atomics under
   `cfg(loom)`, and every atomic operation of the kernel goes through it. Atomic orders are
   loom's to prove, bounded states Kani's, undefined behaviour Miri's: each its own share.
2. At 0, the release traps (`fatal::trap`), on three conditions: the trap is not a panic (no
   unwinding, no formatting, no string, nothing the no-panic rule P6 reads), it is the one fatal
   statement of the repository and `unsafe_inventory_gate` knows its location, and OK-2 changes
   `checked_sub` to the trap only after OK-1's types make the branch unreachable.
3. The `_z_rc_*` doors keep zenoh-pico's bound (the promise layer) and gain no trap.
4. A child that lies in its parent's places reads the parent without counting it, through the
   kernel's `Under` (3.2, I12); no second definition stands outside the kernel.
