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
