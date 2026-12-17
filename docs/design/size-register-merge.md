# The size register merged by its entries

Status: (a) is built for the steps and the readings, 2026-12-17: a step is a file of
`deploy/size-steps/register/`, a case's reading and rows one of `deploy/size-steps/readings/`,
and `deploy/size_register.toml` keeps the head (the families, whose order is their meaning, the
accepts and the documents). The proposal below, written 2026-12-11, chose (b); it was not built. It follows the move of the register's view to
the landing's derive (`size-view` in bx.toml; scripts/lib/size_register_gate.py, "The view"), which
took the view out of every lane's commit.

## What is left

The view no longer meets, but two lanes can still meet in `deploy/size_register.toml` itself,
one text file of about 1,700 lines that every size lane edits:

- two lanes that each add a `[[step]]` at the end of the steps add at one place, and git stops
  the merge though the two steps share no key;
- two lanes that change neighbouring lines of one step, or of two adjacent ones, meet the same way;
- two `--refresh` runs of one case rewrite its `[[reading]]` and its `[[row]]` block, and the
  later reading is the one the register should hold.

Rows of different steps several lines apart merge clean today; the cases above do not.

## Two structures

(a) One file a row: `deploy/size_register/<kind>/<id>.toml`, a step, an accept, a document, a
family each in its own file, the readings and rows of a case in one written file. Two lanes then
meet only where they change one entry. Its costs: the order of the families is part of their
meaning (a body goes to the first family whose pattern finds it), so a family's file needs an order
key that two lanes adding a family would again both write; a step and the families it names stop
being read in one place; and every reader of the register (the gate, its `--refresh`, its view,
the lanes' notes) changes how it reads.

(b) One file, merged by its entries: a `[land.merge.size-register]` driver
(`size_register_gate.py --merge %O %A %B %P`), as the size ledger, the row tables and the doc
rows have. It reads the three copies, keys each entry (a family and a step by `id`, an accept by
case, area and family, a document by `path`, a reading by case, a row by case, area and family),
takes each side's added, changed and removed entries, keeps the families in base order with each
side's new ones after it, and refuses by name an entry both sides changed differently, which
returns the item as a conflict. The rows and readings below the mark are written again by the
code that writes them (`render_records`), so they stay in the order `--check` holds. The same
driver goes in `.gitattributes` for a session's own clone.

## The proposal

(b). It keeps the register one document a reader reads in order, it is the form this repository
already uses for every other shared table the landing merges, and it reaches the landing's early
trial too (the clone's `info/attributes`, bx RFC 0103). Its tests are the replay of the merges that
met in the register, each side's entry kept, and a refusal for an entry both sides changed.
