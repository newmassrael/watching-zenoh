# A chain read in place

Status: in progress, 2026-12-26.

A chain of extensions is read by one walk that every codec's chains share, and each entry is judged by
the rules of the message it is on. A build may name a chain whose codec holds that walk itself
(`STRAIGHT_CHAINS` of `xtask/src/main.rs`, SCE ADR 0225, D7). It costs the loop once more, so a chain is
named only for a cell it moves.

## 1. A token's retraction

The retraction of a token carries one extension, the key it named (`wire_expr`), whether or not the
receiver still knows the token's number. The cell is what a session pays to take one in, on the default
form (M: `f47be6a204e` before, `8be52aeeda8` after, twenty link orders; the reference at `81988fb4501f`).

| undecl/tkl, session 2 | before | after | reference |
|---|---:|---:|---:|
| instructions, one thread | 5,019 | 4,888 | 4,817 |
| instructions, threads | 5,541 | 5,409 | 4,217 |
| lines missed in L1, one thread | 409 | 400 | 270 |
| lines missed in L1, threads | 446 | 430 | 327 |

**The cell is not won by it.** With one thread 71 instructions are left, and with threads 1,192.

Of what a retraction runs and a declaration does not, the chain is 428 instructions before and 298
after, where the reference's reading of the message grows by 269:

| body | after (M) |
|---|---:|
| `judge_entry_body` | 125 |
| `lend_view`, which the walk is now read in | 45 more |
| `ExtZbufIn::read_into`, `ExtEntryView::read_into`, `WireExprExtBodyIn::read_into` | 32, 31, 27 |
| `SceReader::begin_within`, `ChainAdmission::show` | 20, 18 |

What went is `walk_chain_by_document`, 135, and the count of an identity's rank, 40.

The images grow by 800, 640, 640 and 704 bytes (nostd, pdef, api, ship), static RAM 0, over
`359719be458`, whose output is the same but for the name.

**What is to pay it back.** The chain states one identity, and that entry is its last wherever a peer
writes one. A read that compares the first byte with that entry's header reads the entry there and
leaves every other chain to the shared walk, with no loop of its own. That form is the generator's, and
is asked of it: 250 to 350 bytes in place of 800, and 170 to 190 instructions in place of 298 (E).
