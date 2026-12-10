# Theorems by parts over a set, with a budget that does not depend on the machine

Status: request to the SCE session, from wz's transport proof (`docs/formal/app-transport/proof/`).
Read against the SCE revision wz pins (`vendor/sce`, ac5e3072e).

## What wz has and what judges it

`docs/formal/app-transport/models.json` is judged by `sce-codegen formal models` in Layer FM: every
TLC run, and, from the commit before this request, the inductive invariant `IndInvBounded` (`inductive`,
Apalache, base, step and implies at four sizes). The TLAPS proof of the same model, 52 modules that
prove `Spec => []IndInv` and `Spec => S!Spec` for every size, is judged by nothing: it is run by
hand (its README, "TLAPS"). The judge of theorems, `sce-codegen formal theorems` (ADR 0179), proves
only the skeleton it prints from a `theorems` entry, and ADR 0179 rejects judging hand-written
skeletons ("Alternatives rejected"). So the proof has to move onto the printed skeleton, with
lemmas and hints where a cell needs more; ADR 0179 D6 (3) names this proof as the case the forms
were measured on. Three forms of the proof have no counterpart in the skeleton as printed
(`sce-build/src/formal/tlaps_skeleton.rs`, `Printer::step` and `Printer::refinement_step`), and one
property of the runner (`sce-build/src/formal/tlaps.rs`, `runs`) makes its verdict a function of the
machine.

## 1. A part of the invariant over a set

The invariant is `IndInv == TypeOK /\ IndRest`, `IndRest == G1 /\ .. /\ G12 /\ \A l \in Links :
LinkInv(l)` and `LinkInv(l) == L1(l) /\ .. /\ L43(l)`. Every step module proves the per-link part
by opening the quantifier and proving each conjunct at the new link, with the hypothesis that every
link satisfied it before:

```
<1>44. ASSUME NEW j \in Links PROVE LinkInv(j)'
  <2>0. LinkInv(j) /\ \A i \in Links : LinkInv(i)
    OBVIOUS
  <2>1. L1(j)'
    BY <2>0 DEF Writable, L1, LinkInv, ..
```

A part of a `theorems` entry is a name of no argument (`Theorem::invariant.parts`, checked with
arity 0 in `theorems::declared_one`), and its cell is `<1>k. Ck'` proved by one `BY`. Declaring
43 parts `AllLk == \A l \in Links : Lk(l)` leaves each cell to a back end that must find the
instance itself, over a goal the hand proof splits on purpose; a lemma per cell restates the
action's hypotheses 43 times per action, 25 actions, which is the structure ADR 0179 says is
generated.

Asked: a part may range over a set, `{"name": "L1", "over": {"name": "j", "set": "Links"}}` beside a
plain name, defined with one argument. The invariant's definition is then `TypeOK /\ C1 /\ .. /\ \A
x \in S : P1(x) /\ .. /\ Pm(x)` (the per-set group in one conjunct, as wz writes it), each cell of
such a part `ASSUME NEW j \in S PROVE P(j)'` with the group of every element as its hypothesis, and
its QED assembles the quantifier. The run without a part (D4) takes out one `P` as it takes out one
`C`. The cell hints address it by `P`, as now.

## 2. The type invariant by its conjuncts

`TypeOK == TV1 /\ .. /\ TV37`, one conjunct per variable, and each step module proves `TVi'`
cell by cell; most are `BY DEF A, TVi, TypeOK`, a few need a step of their own (the machine's
`TV1'`, an `EXCEPT` read back). The skeleton has one cell `TypeOK'` (`Printer::cells`), so the 37
obligations become one, and a type invariant cannot be named as parts (`theorems::declared_one`
refuses the type invariant among them).

Asked: `"type_invariant": {"name": "TypeOK", "parts": ["TV1", ..]}` beside the plain name, with a
cell per part and `DEF TypeOK` kept in every leaf, as now.

## 3. A budget the verdict does not depend on

The runner asks tlapm for `--toolbox 0 0 --nofp --threads <n>` (`tlaps.rs`, `runs` and the
proving run), so every obligation is bounded by the back ends' default time limits, and the skeleton
prints no proof method; a hint cites names only (`theorems::is_cited_name`), so it cannot carry
one. Whether a heavy cell is proved then depends on the machine's speed and load, a verdict the
discharge cache must not keep and a lane cannot reproduce. wz's proof is being moved, in a
lane of its own, to Z3's deterministic resource limit and no clock (each module
`USE SMTT("r10")`, 30,000,000 units; the heaviest cells split until each needs under 3,000,000).

Asked: a theorem declares its budget (`"budget": {"smt": {"rlimit": 30000000}}` or as the pin of
TLAPS spells a back end's deterministic limit), the skeleton prints it in every module it writes,
and it is part of each module's discharge key (ADR 0169 D6); with none declared, the run is as now.

## 4. A refinement step by its cases (smaller)

Each refinement module splits the step by the promise action it maps to (`OpenHeard`: `S!Up` when
answered up, `S!Gone` when refused, else the mapped state unchanged), each case with the mapped
variables' new values as steps. The skeleton's `RefStep<A>` is one leaf `BY DEF A, P!Next,
P!vars`. This one can be met today by a lemma per action and a hint (`hints.refinement.actions`),
which ADR 0179 provides; asked only if SCE prefers the cases declared (`"cases": [{"when": "..",
"promise": "Up"}]`) to lemmas that restate them.

## What wz does once these land

- `AppTransport.tla`: `IndInv` defined flat as section 1 reads it, with `RefInv`'s six facts among
  its per-link parts (the skeleton proves the refinement under the theorem's own invariant).
- The assumptions (`Assumptions`, `PartsIn`) and the lemmas the heavy cells need as modules beside
  the manifest, and a `theorems` entry with the hints; `proof/` removed.
- Layer FM gains a TLAPS leg (`formal install --tool tlaps`, then `formal theorems`), on a lane whose
  machine carries the pinned TLAPS: the install builds Isabelle's heaps, which no hosted runner of
  the lane's 60 minutes finishes.

Until then the 52 modules are run by hand, as their README says.
