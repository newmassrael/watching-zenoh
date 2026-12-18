# One chain walker an image: the wz side of C2' (contract)

Status: design, 2026-12-18, waiting for SCE's answer to the request that carries C2' (SCE-00).
Nothing here is implemented. This is the wz side of the register row `codec-rx-C2`
(`codec-rx.md` section 3, cause C2) and of rule 5 of `rx-hand-read.md` section 4: at completion
an image holds one chain walker, and every read of a chain, generated or written by hand, calls it.

Basis: the coordination session's line table of `by_hand::walk_chain|walk_chain_with` at
`08285a0429` (RXH-1, branch `rxh-push-1218`), cases `pico-api-coop-nostd` and
`pico-client-coop-nostd`. Figures with a body or a line name are that table's; a figure marked
*est.* is this note's and holds nothing until a tip is measured.

## 1. Where a walker's bytes are

| body | api | client |
|---|---:|---:|
| `walk_chain_with::<ExtEntryWalk, ChainAdmission, &ChainAdmit, 0>` (the runtime's) | 1,002 | 945 |
| `walk_chain_with::<QueryExtensionsWalk, ChainAdmission, &ChainAdmit, 1>` (the Query's) | 1,058 | 1,039 |
| `by_hand::walk_chain` (RXH-1, the Push's chain alone) | 651 | 620 |
| `ChainAdmit::admit` (the admission's interpreter, shared) | 1,149 | - |

What the hand walker's 651 B (api) are, by the source line its bytes are read from:

- 75 B `Maybe::set` (`table/layout.rs:136`) and 17 B of the slot's bounds check: the entry, read
  into a local, copied into the view's slot.
- 44 B `SceReader::new` (`reader.rs:112`) and 33 B `verdict` (`reader.rs:151`, `:153`): the
  reader a known body is judged in, which `ChainAdmit::admit` holds a second time.
- 106 B of prologue, epilogue and code of no line: five arguments and the values live across the
  hook's calls.
- 53 B the entry's read (`ext_entry.rs:1564`, `:1565`, `:1526`), 55 B the hook
  (`ext_admit/chain.rs:522`, `:532`, `:403`).

The runtime's walker holds the same work and, at each of its 36 call sites in `out/wz-codecs` (31
by `ExtEntryWalk`, 4 by `ExtEntryHeldWalk`, the owned form an image with an allocator reads, 1 by
the Query's walk), seven arguments, two of them structs by value (`ChainScan`, `Kept`) and one a
trait object (`Option<&mut dyn Judge>`, the generated `Noted` of `msg_put` and `query`);
`codec-rx.md` reads 2,570 B of api at the line of the call (`chain.rs:1111`).
zenoh-pico's same work is one iterator of three register arguments (`_z_msg_ext_decode_iter`,
120 B) and the entry's decode (76 B, 85 B, 51 B): about 330 B.

## 2. The contract

One walk, which every read of a chain of extension entries calls through its hook:

```rust
fn walk(
    &mut self,                      // the hook: ChainHook<'f, ExtEntryView<'f>>
    reader: &mut SceReader<'f>,
    rule: &'static ChainSiteRule,   // the site's rule, a static of numbers
    keep: &mut Kept<'_, ExtEntryView<'f>>,
) -> u32                            // how many entries the chain holds
```

1. **Four arguments, each a pointer.** Every target the images are built for passes them in
   registers. The site, the map from an identity's rank to its slot (`by_rank`) and the map from a
   rank to the kind a gate asks for are in `ChainSiteRule`, a static a site, which points at the
   scan table its chain shares with the chains of the same rule (docs/adr/0225). A chain of
   extension entries carries no input, so `ChainScan { args: [] }` is not passed.
2. **The walk is a provided method of `ChainHook`**, whose body is the runtime's walker, so a hook
   that does not name it reads as today. A hook may name its own: wz's `ChainAdmission` names
   `by_hand::walk_chain` reshaped to this signature where that walker is the smaller (rule 5 of
   `rx-hand-read.md`), and the generated reads and the reads by hand call the same one. One hook
   type an image and one entry walk give one instance an image.
3. **What a gate reads of a chain is noted by the keep**, by the rank of the identity the
   admission found (`Kept::noting`): the generated `Noted` judge and its trait object go.
4. **The admission is `ChainAdmit`'s, one body out of line, shared.** A walker states no
   identity of its own: the hand reads' `fn(u8) -> Known` matches (`push_ext` and the ones to
   come) go, and with them the second statement of a chain's identities in wz. The admission is
   called in two halves, so that an identity is looked up once:
   - `rank(carrier) -> Option<u32>`, from the entry's header before its read (the identity, as
     `noted` finds it today);
   - `judge(rank, set, site, bytes, seen) -> Result<bool, RefusedEntry>` after the read: the
     reserved encoding first, then the identity, the repeat, the body read by the codec the set
     names (`read_body`), and the unknown mandatory entry, in the order `admit` judges them now.
     The reader a known body is judged in is this body's alone.
5. **An entry is read into its slot.** The walker peeks the header, finds the rank, and reads the
   entry with the entry view's `read_into` into the place the slot of that rank holds
   (`Maybe::insert`), or into one local where the view keeps none. Nothing is copied after the
   read. A slot written by an entry the walk then refuses, or whose read fails, is never read: on a
   refusal the view is not to be read (the contract every read of the codec states). The last entry
   of an identity is the one its slot holds, as today.
6. **The order of a step**, held from the runtime's walker: read the entry; if the read failed,
   stop; judge it (a refusal is recorded in the reader and handed to `ChainHook::refused`); show it
   (`ChainHook::entry`, its refusal recorded); count it; note it; the chain ends where the entry's
   flag says none follows, or at the chain's depth.
7. **The answer is the count, one register.** A struct of two words is returned through memory
   under the Arm procedure call standard, which would make the four arguments five. Where the
   first entry ends, which a list of one entry or more reads (`ChainScanned::first_end`), is
   noted by the keep. The caller makes the list (`ListView::new`, `settle`) as today.

## 3. Who does what

SCE (the request C2', carried with SCE-00):

- `ChainHook::walk`, provided, with the four arguments; every generated read of an extension chain
  calls `_hook.walk(cursor, &SITE_RULE, &mut keep)`.
- `ChainSiteRule` statics in place of the site, `ChainScan` and `Kept::new`'s map at each call;
  `Kept` notes where the first entry ends.
- `ChainAdmit::rank` and `ChainAdmit::judge` public, out of line; `admit` is their composition.
- The notes of a gate by `Kept::noting`; no `Judge` trait object at a site.
- The walk reads into the slot (item 5).

wz:

- `ChainAdmission` names its `walk` only where the hand walker is measured smaller than the
  runtime's on the same chains; otherwise `by_hand::walk_chain` is deleted and the hand reads call
  the provided one.
- The hand reads (RXH) call `hook.walk` with their site's rule; `push_ext` and `read_known` go.
- The oracle test of the walker (`the_walker_by_hand_walks_as_the_runtimes_walker`) holds the
  override to the provided walk on every site's rule of the codecs and under every rule set the
  build has, and stays for as long as the override does.

## 4. What it deletes

| body | api *est.* |
|---|---:|
| the second walker: `walk_chain_with::<ExtEntryWalk, ..>` or `by_hand::walk_chain`, the larger | -651 to -1,002 |
| at the 31 sites of extension entries, three of seven arguments and two structs by value | -1,400 to -2,100 |
| the hand walker's judgement (`push_ext`, `read_known` and their body reader) | -100 to -150 |
| the copy of a kept entry (item 5) | -75 |
| the `Noted` judges (`msg_put`, `query`) | -50 to -150 |

Together -2,300 to -3,500 B *est.* in api. An image with an allocator also reads the owned form
(`ExtEntryHeldWalk`, 4 sites), a second entry walk and so a second instance; whether the owned read
keeps it is outside this note. The Query's own walker (1,058 B) is outside these figures too:
its entry is the Query's form of an extension (`QueryExtensionsWalk`, one input), so it is a second
instance as long as that form is read by a walk of its own. Whether it is read as an extension
entry, its input carried by the keep, is SCE's question in C2' and decides whether the target is one
walker an image or two.

The target, per case, is zenoh-pico's same work (section 1): one walker and its entry decode, about
330 B, plus the shared admission, which zenoh-pico holds as a `switch` a message.

## 5. Steps

None is taken before SCE's answer: the walker's signature is the seam, and a wz step on either side
of it would be undone by the other. On the answer, in this order, each step measured against its
merge-base with main:

1. Move `vendor/sce` to the runtime that has `ChainHook::walk` and the site rules; the generated
   reads call the provided walk. `by_hand::walk_chain` stays beside it.
2. Reshape `by_hand::walk_chain` to the contract (items 4 and 5); measure the two walkers on the
   same chains.
3. Keep the smaller: either `ChainAdmission` names the hand walker, or the hand walker is deleted.
   The replacement is complete when one walker is in each image.
