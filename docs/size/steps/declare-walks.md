# What a declaration reads twice

Status: in progress, 2026-12-25.

Diet steps DW of the declaration of a subscriber or a queryable. The cell they come from is the open of
a second session of a process, whose application declares its entities before it starts the session: on
the packaged C library of `a3c5f5a8c1c` that open passes 283 functions, and about 8,300 of its 30,461
instructions are the declarations'. Every other declaration takes the same path.

## 1. DW-1: a kind's rows counted only at its bound

Each kind of entity has a bound of its own in the one table of entities, and so has each plane in the
table of write filters. A declaration learned whether its kind had room by a walk of the whole table,
and by a second one of the slots kept past rows whose retractions are owed.

Whatever counts under a kind has a slot of the table, a row that stands and a slot kept past one alike.
So where the slots taken, which the table counts already, are fewer than the kind's bound, the kind has
room whatever took them, and nothing is walked. Where they are not, the walk decides as before: room,
a full kind, or one whose retractions are owed.

No count per kind is kept: it would be memory in every session, and a number that has to agree with the
rows. The two walks cost 425 instructions in the two declarations of the cell.

## 2. DW-2: a checked view's text read once

`z_view_keyexpr_from_str` read its text three times: as UTF-8, for each chunk's end, and for each byte's
place in the key grammar. The walk that finds a chunk's end now judges its bytes, and answers whether
one was past ASCII: a text with none is UTF-8 and is not read again. One that has such a byte is read a
second time as UTF-8, as before.

A byte's place in the grammar was looked up in a table of jumps, one in each body that judges a byte. The
bytes the grammar names lie at and below `*`, but for `/` and `?`, so one comparison tells a letter
from them first and no table is made.

Counted with callgrind on the nostd image, a view of a text of 29 bytes: 771 instructions before the step
and 580 after it.

The status of the walk is zenoh-pico's, stopped at the first chunk that needs a rewrite or is refused, and
a test holds it to the chunks judged apart over every text of up to five bytes of an alphabet of eight.

What is left: the facts the matcher keeps of a row's key are read when the row is put. A view has no word
the door could hand them in, since the words of its struct past the text are the declaration's and the
engine's in every other key.
