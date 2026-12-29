# Where a token stands, read by one look

Status: in progress, 2026-12-26.

Diet TKS. The cells it is for: a token's state read by a program whose session has one peer, on many
threads and on one, for a token on a plain key and for one on a declared key.

## 1. What a read costs, body by body

Instructions of one `zext_liveliness_token_get_state` on many threads, counted at `579ff3e448e`, and
what is expected after the step, which is an estimate and no reading.

| work | before | after | how |
|---|---:|---:|---|
| the row, looked for by its word, then for its id and links, then for its told set | 213 | 22 | one look at the slot, at the word's whole generation |
| the walk of the faces: an iterator's step, the table's step, a visitor called for each | 168 | 45 | the reader's own loop over the held places |
| the hold let go: whether anything moved, compared | 50 | 20 | a read lets go as one that changed nothing |
| the door, the engine's hold, the answer made and copied | 255 | 125 | the answer is written where the program holds it; whether the session closed is asked of a read that answered nothing |
| in all | 686 | about 210 | |

On one thread no count of the engine is taken for a read: no other thread lets go of a session while
one runs, so about 20 fewer.

The conditional branches of a read were 89, and are reckoned at about 30. The mispredictions move with
where the linker places the code, so a read is judged by its branches and by twenty link orders.

## 2. TKS-1

A word names a row by its table, its whole generation and its place. A slot holds the row, and past it
the faces the row is told to. So one look at the slot answers the id, the links and the told set
(`SessionTables::standing_token`).

| way of finding the faces that are up | instructions for one face | holds for a router's faces |
|---|---:|---|
| an iterator whose step is a call, and a visitor that is one too | 168 | yes |
| the places of the set of faces that came up | about 45 | no: a router's faces are not in it |
| the reader's own loop over the held places | about 45 | yes |

The third is taken, by both readers that answer link by link: the token's and the write filter's.

Deleted: `Session::each_link_in`, `link_sets::LinkUp` and `link_sets::LinkVisit`.

## 3. TKS-2: the answer kept in the token's row

Read off `94befa2e78f`, on one thread, a state costs 251 instructions, and the reference reads 183. The
walk of the faces and what it asks of each is what is left, and it finds the same answer at every ask
until a link moves or the token is told to one more.

So the token's row keeps the answer beside what it was read at: the set of faces the token is told to
and the count of the links' changes. An ask compares the two and answers.

| what may change an answer | how an ask sees it |
|---|---|
| the token is told to a face, or a replay reaches it | the told set in the row is another |
| a link is lost, or one comes up | the count of the links' changes is another; a face is given its peer's facts and its name, and loses them, in the hold that moves the count |
| a link owes the token | nothing is kept: only an answer told on every link is |
| a group is joined | nothing is kept and nothing kept is read: a group's peers move no such count |
| a router's faces come to be spoken to by the router | an answer kept before stands, since such a face counts as told |

Nothing is written where any of these happens, so no such place can be forgotten: a comparison is made
at the ask instead.

| part of an ask, on one thread | before | after, expected |
|---|---:|---:|
| what the bench runs around the door | 49 | 49 |
| the door and the answer's making | about 67 | about 67 |
| the look at the slot | about 40 | about 40 |
| the faces walked | about 90 | 0 |
| the comparison | 0 | about 12 |
| the lock's own body | 5 | 4, in line |
| in all | 251 | 166 to 176 |

The 251, the 49 and the 5 are readings; the rest are estimates. The first ask after a change walks the faces and keeps what it
found, about ten more than before.

Where it lies: a token has no callback, so its row has 24 bytes a callback's row uses, and the row is no
wider. The room holds a told set of one word. A library whose sessions hold more than 63 faces, and one
whose pointers are 4 bytes, keeps nothing and walks at each ask.

A debug build reads the faces at every ask the row answers and fails where the two differ.

Nothing is deleted by this step beside the row's old empty form: the walk stays, as the one body that
reads an answer to keep.

## 4. The usual ask takes no jump

Read off `873473b2c00`, on many threads, an ask misses 0.46 of a branch on average over twenty link
orders. None of the branches changes its answer from one ask to the next. Two of the library's are
always taken, and in seven of the orders one shares its place in the predictor with a branch of the
caller that never is, so each turns the other's guess:

| branch | always taken because |
|---|---|
| whether the session closed while the lock was waited for | it did not |
| whether a group is joined | none is |

Which order meets which is a matter of addresses, so no order is a cure. What is: the rare end of each
question is told apart (`core::hint::cold_path`), and so is the refusal of a call's arguments, so the
code after a branch is the usual ask's (`TKS-3`).
