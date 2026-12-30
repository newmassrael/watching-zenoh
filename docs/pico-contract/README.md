# The contract of zenoh-pico, in clauses

wz's pico ABI is the core's preset of zenoh-pico. This directory says what zenoh-pico promises the
program that calls it, a document a group of functions, and what of each promise wz answers alike and
what apart. A difference has one of five classes:

| Class | The verdict of its cell | What it says |
|---|---|---|
| the same | `compared` | the two libraries answer alike |
| a stronger guarantee | `stronger` | zenoh-pico's answer is undefined there, and wz has one |
| a named policy | `policy` | both answers keep the promise, and the owner chose wz's default apart from zenoh-pico's, which a build of the zenoh-pico preset keeps |
| a defect of zenoh-pico | `pico-defect` | zenoh-pico breaks the promise, and wz keeps it |
| a defect of wz | `wz-defect` | wz breaks the promise today, and a test holds the wrong answer until it is repaired |

The class is judged in one place, the cell's row of `deploy/capi-pico-differential/cells.toml`
(`docs/capi-pico-differential.md`, section 11). A clause names its cells and states no class: the gate
reads it off the rows and prints it, so a document and a row cannot disagree.

## The form of a document

A line `Subjects:` names, in backticks, the functions and values of options the document is about.
Each clause follows as a heading `## <document>.<name>`, the promise in prose, and four entries in
this order. An entry goes on over the lines below it that are indented.

- `protocol`: where zenoh's protocol, or the zenoh that speaks it, states the promise;
- `documents`: where zenoh-pico's public headers, its documents or its own tests do;
- `source`: the place of zenoh-pico's code that does it, or fails to, which every clause has;
- `cells`: the cells that judge it, each a row's key in backticks or a pattern of keys (`*`, `?`,
  `[...]`), or `not judged: <why>` where no cell does yet.

Evidence is a place, its path and a text of it in the anchor form the tree cites upstream by. The first
two entries say `silent` where nothing states the promise. The order is that of what was promised: the
protocol binds zenoh-pico as it binds every node, its documents promise a program more, and its source
promises nothing and shows what a program meets. Which promise decides where two disagree is another
question, asked in another order (`docs/capi-pico-differential.md`, section 4.5).

## What the gate refuses

`scripts/lib/capi_pico_differential.py --check` refuses a cell of a subject that is of no clause or of
two, whatever its verdict, so a difference of these functions cannot stand outside the contract; a
pattern that meets no cell; a subject two documents name or that has no row; an entry missing, out of
order or citing nothing; and a text zenoh-pico's file does not hold at the pin. The texts of zenoh are
looked up in its checkout by `scripts/wz-verify.sh upstream_citation_anchor_gate`. It prints how many
functions and values the documents cover, how many clauses hold a cell of each class, and how many no
cell judges.
