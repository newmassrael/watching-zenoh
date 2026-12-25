# A token declared: the saying side's instructions

Two cells of the declared entities cost more instructions than the reference where both sides follow zenoh-pico's line: a
liveliness token declared by a session that has a second one open, one thread, on a plain key and on a wild one. Measured
at main `7b92df0fe0d`, twenty link orders. Every other declaring cell is won.

| cell | wz | reference | over |
|---|---:|---:|---:|
| `decl/tok`, session 2 | 7,268 | 7,127 | 141 |
| `decl/wtk`, session 2 | 7,376 | 7,127 | 249 |

The three steps below take back 320 (E), 71 more than the larger of the two. Each is work the reference does once or not at
all and that this side does a second time.

| step | what goes | read on (M) | taken back (E) |
|---|---|---|---:|
| T1 | the look at each byte of a program's key for the bytes a chunk is judged by | `canon_status` 209 | 100 |
| T3 | three readings of the table of what was said, for one entry | `say_declared` 192, `entry` 130, `hold_told_slot` 78 | 140 |
| T2 | the second making of the key a declaration names, beside the one its key row holds | `kept` 202 and 232 | 80 |

## 1. T1, the key judged by words

`canon_status` answers whether a key is in canon form, and whether it is ASCII and so needs no second reading as text. It
read each byte, and asked of each whether it ends a chunk and whether the grammar names it. Nearly every key a program
names holds none of the four bytes the grammar names, so the answer is that each chunk is there.

The bytes are read a word at a time. A word holds a `#`, a `$` or a `*` only where a byte of it is below `-`; `/` and `?`
differ in one bit, so one comparison marks both, and the bit tells them apart; an empty chunk is a mark right after
another. The last word is read again over the end of the one before, so no byte is read alone.

| the key | what is read |
|---|---|
| plain chunks, a word or longer | each word once, and the last bytes in one more |
| one chunk the grammar has a say in | the words before it, then the walk from the start of its chunk |
| shorter than a word | the walk |

One body goes on answering: the walk judges what the words do not, and starts where they stop. Memory: none.

One loop reads the last word by the steps it reads every other by.

## 2. T3, the table of what was said read once

An entity declared writes one entry of the table of what was said to the peers, under its slot. `entry` read the slot's
place in its column to ask whether the set there is a former row's, once more to drop what that row still owed, and once
more to hand the entry out.

The place is read once. A set whose generation is not the row's is written over there, and what it held goes to a cold body,
which lets go of a retraction still unpaid; a set that owed nothing calls nothing. The body is the one by which the table
drops its entries as it goes, so `drop_entity_gone` is deleted. 70 of the 140 (E) are taken here; the other 70 lie in
`hold_told_slot` and `say_declared` and stay to be shown. Memory: none.

## 3. T2, the key an entity shares with its declaration

An entity whose key the program declared names that declaration, and its row keeps the same text. The row's key was made as
any other is: the session's keys walked for a block of the text, the one the declaration holds found, one holder counted.

The declaration is at hand already, as its hold is what the entity's row keeps. Its key is read against the text, one
compare, and one holder more is counted; a declaration of another text, as a row on a set may name, leaves the row to
make its own. An entity that states no declaration of its own makes its key as before. Memory: none.
