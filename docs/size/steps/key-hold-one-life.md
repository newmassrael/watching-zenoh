# A declared key's life: one count, taken and given back at its row

Status: design, 2026-12-16, lane edge-doors. Step KH-1 (section 5) is built on its
branch and measured (section 5's last table). Every other byte figure of this note is a reading of the twin explain named in section 1, and
the step's figures are estimates, marked so.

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
| the release DLL for x64 Windows, no case of the ledger | -536 | 86 B past its top |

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
