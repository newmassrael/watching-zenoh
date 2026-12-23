# A declared key's life: one count, taken and given back at its row

Status: design, 2026-12-16, lane edge-doors. Step KH-1 (section 5) is landed and measured
(section 5's last table); step KH-2 (section 7) is built on its branch. Every other byte figure of
this note is a reading of the twin explain named in section 1, and the steps' figures are
estimates, marked so.

## 1. The reading

The doors family's key expression job loses in every case, and the key expression job beside it
wins by more (the job ledger of `2046ddc676`, `deploy/size_ledger.json` jobs):

| case | doors/keyexpr wz | zenoh-pico | keyexpr wz | zenoh-pico | both wz | both zenoh-pico |
|---|---:|---:|---:|---:|---:|---:|
| pico-api-coop-nostd | 4,599 | 2,305 | 8,589 | 14,302 | 13,188 | 16,607 |
| pico-peer-coop | 4,434 | 2,062 | 8,082 | 13,423 | 12,516 | 15,485 |

The bodies below are the client case's twin explain at `59a1f16e3d`
(`explain-pico-client-coop-nostd.json`), every area summed.

## 2. What the doors already share

No door converts a key of its own. Every door that makes a key of text (the `z_view_keyexpr_from_*`,
`z_keyexpr_from_*`, `*_autocanonize` and `z_keyexpr_is_canon` doors) is a 13 to 16 B call of one
body, `key_from` (627 B), which its flags steer. A join and a concatenation are `key_compose`. A
copy of every kind of loan is `DeclaredKeyexpr::kept_with`. A loan is read by `lent_of`, and a
key's wire form by `wire_key_on`. Each of those is one out-of-line body. zenoh-pico's doors
are 44 to 140 B each because each inlines its work. So no conversion copy is left to delete.

The declared key is held by one count. `KeyexprCount`, at the head of the declaration's row in
the session's tables, is the only count. The door's `Declaration` and `Covering::hold` are the
row and that count's address, not a second count. One engine body gives a hold back
(`Declarations::let_go_of_keyexpr`). The `KeyHolds` forwards of each engine are
`#[inline(always)]` onto the engine's one body. `SharedSession` is the other engine
(`wz-capi-core`), not in these images.

## 3. Where the family's bytes are

The family loses by placement. zenoh-pico's declared key (`_z_declared_keyexpr_*`,
`_z_keyexpr_wire_declaration_*`) lies in `src/session/keyexpr.c`, whose bytes its key expression
job takes. wz's (`DeclaredKeyexpr`, its copy and its drop) lies in `wz_capi_pico::keyexpr`, whose
bytes the doors family takes. A row of the job ledger that gave the declared key's bodies to the
key expression job, as zenoh-pico's own are given, would read the two sides alike. That is a ledger
decision and is not made here.

One work loses by job, the key's life after its declaration (the declaration itself is the
declaration step's, l3-decl's L3-1):

| work | wz bodies | wz B | zenoh-pico bodies | zenoh-pico B |
|---|---|---:|---|---:|
| copy a held key | `kept_with` 552, `hold_shared` 155, `Session::retain_keyexpr` 171, `z_keyexpr_clone` 138 | 1,016 | `_z_declared_keyexpr_copy` 111, `_z_resource_copy` 67, `z_keyexpr_clone` 9 | 187 |
| let a held key go | `DeclaredKeyexpr::drop` 205, `z_undeclare_keyexpr` 220, the tables' `release_keyexpr` 268, `Session::release_keyexpr` 144, `let_go_of_keyexpr` 148, `undeclare_keyexpr` 131, `Declarations::retract_keyexpr` 102, `z_keyexpr_take_from_loaned` 39, `release_key` 27 | 1,284 | `_z_unregister_resource` 220, `_z_undeclare_resource` 209, `_z_keyexpr_wire_declaration_undeclare` 198, `_z_declared_keyexpr_move` 152, `z_keyexpr_drop` 119, `z_undeclare_keyexpr` 99, `_z_resource_free` and `_clear` 100, `z_keyexpr_take` 49, `_z_keyexpr_wire_declaration_clear` 9 | 1,155 |
| the life | | 2,300 | | 1,342 |

`kept_with` also keeps the text of a key extended from a loan, which is not a copy's work alone;
the copy's loss is the part the step below reaches.

## 4. The old paths that remain

1. **A hold that does not name its row.** `KeyHold` keeps the address of its row's count when
   the engine names it (`KeyHold::placed_at`), and `0` otherwise. For `0`, a copy asks the
   session (`KeyHolds::retain_keyexpr`, `Session::retain_keyexpr`,
   `SessionTables::retain_keyexpr`) under the session's lock. Every engine places every hold
   it hands out (the cooperative engine's `acquire_keyexpr_on_links` and `wz-capi-core`'s
   declaration), so only a hold a test makes takes the session's path. The image still carries
   the path because `KeyHold::share` reaches it.
2. **Two table exits for one hold.** `SessionTables::undeclare_keyexpr` and
   `SessionTables::let_go_of_keyexpr` both release one hold (`release_keyexpr`) and owe the
   retraction. They differ only in the rules: the first ignores `declared-key-retire` and the
   close, for the session a step ended and for a declaration the tell refused. One exit that takes
   the rules is the one hold's going. `SessionTables::retract_keyexpr` is another work, a
   retraction whatever holds the declaration, and stays.
3. **The door's hold in three shapes.** `Declaration { row, head, covers }`, `Covering::hold`
   and `KeyHold`'s parts. A copy turns the parts into a `KeyHold`, shares it and takes the parts
   back (`hold_shared`). Once every hold names its row (1), a copy takes its hold at the count
   (`KeyexprCount::retain`). A drop gives it back there, or gives the last to the session.

## 5. Step KH-1: a declared key held by one count at its row

- `KeyHold::taken` takes the row's count, and `KeyHold::placed_at` goes. A hold names its count
  or holds nothing. The `0` branch of `KeyHold::share` goes, and so do
  `KeyHolds::retain_keyexpr` and its implementations (the cooperative engine's
  `Session::retain_keyexpr`, `wz-capi-core`'s, the router node's and the tests'), and the
  port's `HoldRefused`, which only that path answered. A test that took a hold through the
  session takes it at the count.
- The tables keep one exit for a hold, `let_go_of_keyexpr`, told by `KeyGoes` whether the
  session's rules may keep a told declaration `Retired`. `undeclare_keyexpr` goes, and its callers (the unreleased session, the refused tell, the
  replay's refused declaration, `own_key`'s refusal and `wz-capi-core`'s release) call the one
  exit.
- The door keeps the row, the count's address and the covered length as it does, in
  `Declaration`. `hold_shared` goes, and `Covering::take` takes one hold at the count, refused
  as the count refuses it: `Z_ERR_OVERFLOW` for a full count, and a copy holding nothing for a
  released row.

Deletes: `KeyHolds::retain_keyexpr`, `Session::retain_keyexpr`,
`SessionTables::undeclare_keyexpr`, `KeyHold::placed_at`, `hold_shared`, `HoldRefused`.
Estimate: 250 to 450 B in each case, wz side, from section 3's bodies: the copy's
`Session::retain_keyexpr` (171), `hold_shared` (155, less the count's retain that stays) and
`undeclare_keyexpr` (131, less the choice of rules that stays).

Measured on its branch against the main it stands on, flash, RAM unchanged in each:

| image | bytes | against the estimate |
|---|---:|---|
| pico-client-coop-nostd | -336 | within |
| pico-api-coop-nostd | -368 | within |
| pico-default, no case of the ledger | -320 | within |
| the all-doors DLL for x64 Windows, no case of the ledger | -536 | 86 B past its top |

The estimate's bodies are right and its net is lower than their sum. In the client image the
bodies it names give 457 B back, and the session's wrapper of `let_go_of_keyexpr`, which it did
not name, another 99. The one exit that took the rules grew by 126 B, `kept_with`, which now
takes the hold at the count itself, by 47, and the slot's undeclaration and three bodies beside it by
21 between them. The estimate is low for the DLL alone, for two reasons it did not count: there
`kept_with` shrank by 38 B instead of growing, and each body that goes takes its unwind record
with it (`.xdata` 48 B of the 72 B of read-only data).

Nothing a program sees changes. A copy of a key whose count is full is refused with
`Z_ERR_OVERFLOW`, and a copy made after the close holds nothing. The last holder's going
retracts the declaration. A hold given back on a session a step ended takes the row with nothing
told. A declaration the tell refused is taken back. The tests that read each of these are kept;
the port's tests of a hold the session counted read a hold that names no count instead.

## 6. Boundaries

- l3-decl (L3-1) owns the declaration's entry: `SessionTables::declare`, `declare_keyexpr_on`,
  the engine's `acquire_keyexpr_on_links` and the door's `declare_keyexpr_on`. KH-1 owns the
  life of the hold after it is handed out. KH-1 is built on main without l3-decl's
  commits, which move the same lines of `session_tables.rs`: the one that lands second takes the
  other's one exit, `let_go_of_keyexpr` told by `KeyGoes`.
- decl-sync's replay (`ReplayCursor`) is not touched.
- kxsize's kx-C1, kx-M1 and kx-M2 own the canonical form and the relations. preset-keyexpr owns
  the key expression preset and the judgement of whether a copy still begins with the covered
  bytes (`wz_capi_port::still_covered`, the condition `kept_with` keeps a declaration by). KH-1
  changes how the hold is taken once that judgement admits it, never the judgement.

## 7. Step KH-2: a declared key's text read at its row

### 7.1 What KH-1 leaves

The copy still loses (section 3: 1,016 B against zenoh-pico's 187 B, of which KH-1 deletes
`Session::retain_keyexpr` and `hold_shared`). What is left is one old path in three places:

1. **Two holds for one key.** A key its declaration covers whole holds the row, at its count,
   and apart from it a hold of its text: a block of the session's key arena, counted under the
   session's lock (`KeyAsk::Share` on a copy, `KeyAsk::Release` on a drop), or on use a copy
   of its own on the heap. The row keeps that same text, the declared key, for as long as any
   hold counts it (the arena's `KeyRef`, one block found by content; on use the row's
   `HeapKey`). So the second hold keeps nothing the first does not, and costs each copy and
   each drop the session's lock (in the arena) or an allocation (on use).
2. **`kept_with`'s branch for the same text** (`kept_text` with `KeyAsk::Share`, or
   `owned_text` for a key of no session) exists only for that second hold. It is the one
   caller of `KeyAsk::Share`, whose arms in both `Session::key` bodies, `HeldKey::share`
   and `HeldKey::uncounted` (the share of a closed session) are reached from nowhere else.
3. **`Covering::take` makes its parts a `KeyHold`** to share it and takes the parts back,
   where the count is at hand (`KeyexprCount::retain`). `KeyHold::share` has no caller but
   it and tests, and its `session` argument serves only `KeyHolds::counted_at_row`, a tally
   of the cooperative engine's tests carried by the product trait.

### 7.2 The step

The principle: a declared key's text is held in one place, its row, by the row's one count;
a key the declaration covers whole names the row's text and keeps no copy of it.

- A key its declaration covers whole (`covers` equal to the length of its text, not `0`)
  keeps no text of its own: words 0 and 1 name the row's key, read at the row's count, lock-free,
  by the one reader `SessionTables::key_held`. The head, whose first field is the count, lies
  in its `KeyexprRow` beside the key at an offset the table's policy fixes, and the key is not
  written while the row stands.
- The read stands on a counted hold. `SessionTables::key_held` takes the row's count, and its
  contract (`unsafe`) is that a hold counted there is not given back, nor the tables let go of,
  while the key is read; the one caller, the key that keeps the text, keeps that hold for as long
  as it keeps the text. A row whose count holds a hold is not moved (rows stay where they
  lie on every policy, section `KeyexprHead`), not removed (only its last holder's going removes
  it in the cooperative engine; `retract_keyexpr`, which removes a held row, is
  `wz-capi-core`'s and no key of this door reaches it) and so not taken again (a slot is taken
  only once its row is removed). A key keeps the text past the read in its words, valid while its
  own hold counts the row; at the close the counts are retracted and the rows left where they lie
  until the tables go with the engine, which the key holds (word 3).
- A copy that takes no hold (`Released`, after the close) is handed no proof and keeps its text
  as a key not covered whole does.
- Declaring a key keeps no text before the
  declaration: it reads the text at the row the declaration answers. A key the arena or the
  table has no room for is refused by the declaration before anything is sent, with the code
  the keyexpr door answers a full table with, `Z_ERR_SYSTEM_OUT_OF_MEMORY`, as the text's
  refusal answers it now.
- `kept_with` keeps one branch for the text: a key the covering declaration covers whole
  (`still_covered` admits it and `prefix_len` is its length) names the row's text; any
  other key keeps its text by `text_for` (`KeyAsk::Hold`, the block a text the arena keeps
  already, found by content; on use a copy of its own). The branch for the same text, and with
  it `KeyAsk::Share`, `HeldKey::share` and `HeldKey::uncounted`, go.
- `Covering::take` takes the hold at the row's count and keeps its proof for the text: `Full` is
  refused with `Z_ERR_OVERFLOW`, and `Released` makes a copy that holds nothing, as now.
  `KeyHold::share` goes; its tests take the hold at the count.
- The drop gives back the hold and, for a key not covered whole, the text; a whole key's text
  goes with its row.
- `KeyHolds::counted_at_row` goes. The cooperative engine's tests count a declaration's
  holders at its row (`KeyexprCount::holds`), not by a tally the engine is told of.

Deletes: `KeyAsk::Share`, `HeldKey::share`, `HeldKey::uncounted`, `KeyHold::share`,
`KeyHolds::counted_at_row`, and `kept_with`'s branch for the same text. Adds: the reader
`SessionTables::key_held` and the engine's door to it, and `HeldKey::at_row`, the text words of a
row's key, counted by nothing.

Estimate: 150 to 300 B in each case, wz side, from section 3's bodies and the explain of
section 1: the `Share` arms of `Session::key` (366 for its three arms in the arena, the
share inlined; on use a copy of its own), `kept_with`'s branch (552 for the whole body),
`Covering::take`'s turn through `KeyHold` and `KeyHold::from_parts`'s read of the id, less
the row's text read at a declaration and a copy and the drop's test of a whole key.

What a program sees does not change. A copy and a drop of a key its declaration covers whole
take no lock of the session and, on use, no allocation. A copy of a key not covered whole finds
its block by content (`KeySpace::kept`) where a share named it by address. A copy made after the
close, whole or not, is a copy of its own on the heap where a share aliased the block, refused
with `Z_ERR_SYSTEM_OUT_OF_MEMORY` by a full heap.

### 7.3 Tests

- Red first, in the form whose tables take their memory on use (`tables-on-use`): a copy of a
  key declared whole reads its text at the row's address and allocates nothing. The two tests
  that assert a copy of its own on use (`every_kind_of_loan_is_copied_through_one_body`,
  `a_share_of_a_key_holds_its_block_and_its_declaration`) are turned to the row's text.
- A key extended from a declared one, which its declaration covers in part, and a key of no
  session keep a text of their own, copied as such: the control of the branch kept.
- The invariant, in the threads form (`multi-thread`): a copy of a whole key reads its text
  while another thread undeclares the key it was copied from and declares keys of the same
  length into the place a removed row would give back; the copy's text never changes.
- A copy made after the close holds no count and is a copy of its own, refused by a full heap
  with `Z_ERR_SYSTEM_OUT_OF_MEMORY`.
- A count past its bound refuses a copy with `Z_ERR_OVERFLOW`
  (`a_subscribers_lent_key_is_the_sessions_record_and_a_copy_holds_its_declaration`, kept).

### 7.4 Boundaries

- preset-keyexpr owns `still_covered`, the judgement `kept_with` keeps a declaration by.
  KH-2 keeps that judgement as it is and adds to it only the comparison of `prefix_len` with
  the key's length, which picks the row's text; `still_covered` compares bytes, so a key it
  admits whole is the row's key.
- l3-decl owns the declaration's entry (`declare_keyexpr_on`, `acquire_keyexpr_on_links`):
  KH-2 reads the text at the row the entry answers and changes no line of the entry.
- The key arena (`KeySpace`, `KeysLocked`) and `KeyAsk::Hold` / `KeyAsk::Release` are
  unchanged; every other object of the ABI keeps its text as it does.

### 7.5 The first reading, and what was folded

KH-2 at `dc801caf80` read against KH-1 at `aa57e20921`: +416 (nostd), +576 (pdef), +416 (api),
+528 (ship), RAM unchanged. Three bodies grew, each because a new door stood beside the old one
instead of replacing it:

| body | delta (nostd) | the door that stood beside the old one |
|---|---:|---|
| `DeclaredKeyexpr::kept_with` | +218 | a branch for a key covered whole (take, read at the row, keep) beside the branch for any other key (keep, then take) |
| `z_declare_keyexpr` | +217 | `declare_up_to`'s branch for a whole key beside its branch for a key declared up to a prefix, which no door asks for |
| `DeclaredKeyexpr::drop` | +128 | the row's text tested beside the hold's own give-back, the hold made of its parts at each |
| the engine's `Session` bodies | -147 | the arena's `KeyAsk::Share` arms gone |

`b6346ffdc2` folds the three into one: a key that can hold a declaration is given its text in one
place (`DeclaredKeyexpr::keeping`), which a copy, an extension and a declaration all reach;
`declare_up_to` and its prefix branch are gone; a hold is given back by one body
(`Declaration::give_back`), which the drop and a refused text share. The proof type `RowHeld`,
`KeyexprCount::held` and `KeyHold::row_held` are gone: `key_held` takes the count (section 7.2).
The fold is not measured yet. It lands as KH-2 only if it reads 0 or less in every image; otherwise
KH-2 is withdrawn and its one idea, a declared key's text read at its row, is taken by the one key
form of `docs/c-abi-migration/doors-l4.md` section 12 (D1), which replaces the key's loan forms
whole.
