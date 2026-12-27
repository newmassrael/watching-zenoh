# The stack of a declaration told to a link

Two chains end in the send of a declaration: a declare call that tells the faces what it made
(`declare_row`, `tell_made`), and a look that tells a link what it is owed (`pump`, `walk_owed`).
Both go through `Reach::send` and `write_declaration`. They are the deepest of the one-thread
default form's two sessions as that form is measured at da6c62cf7f4 (**M**, the frames of the
wz bodies on the chain, in bytes).

| chain | session | at 1f258425194 | at da6c62cf7f4 | the reference |
|---|---|---:|---:|---:|
| a declare call | 1, scene second | 3,064 | 3,272 | 2,984 |
| a look | 2, scene watch | 3,144 | 3,336 | 3,096 |

## 1. S2K-11: a change is written where it lies

What grew is one body: `Offer::change`, 224 bytes on both chains, which stood in its two callers
before. A key told by link had it make a second copy of the change with the key whole, and with the
copy the body was past what the compiler lays in a caller.

- `Change::ask_whole` writes the key whole in the change its caller holds, in place of
  `asking_whole`, which took the change and gave another back.
- `Offer::change` is laid in `tell_made` and `walk_owed`, the two bodies that hold the change.

Target: the two chains 224 bytes less each, back under what they were at 1f258425194 (estimated).

## 2. What is left

| frame | bytes (M) |
|---|---:|
| `walk_owed` | 592 |
| `tell_made` | 432 |
| `Reach::send` and the call it hands its link to | 96 and 192 |
| `write_declaration` | 192 |

A declare call is over the reference by 65 more after S2K-11, by these figures. The next step is
designed once what fills these frames is read.
