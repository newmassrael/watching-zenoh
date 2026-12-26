# A dictionary of key ids in one block (replacement KI)

Status: design, 2026-12-26. A structural replacement, judged when it is finished (section 4). The
cells are the first session's prepare and open under a profile whose document states a dictionary
(`open/prepare` and `open/call` of `open-close`). Figures are **M** for a measured run, **R** read
from the source, **E** estimated.

## 1. What is replaced

A dictionary was four blocks of the heap: a counted handle, the text, the rows and the order of
the rows by key, each of a guess that grew. The first session's prepare read the document's list
into them; a second session's asked whether the list was the one a live dictionary holds.
zenoh-pico 1.10.2 has no dictionary, and the reference library's is a constant of its build, so
neither allocates here.

| what a dictionary of 24 entries takes | four blocks (01ea6b82028) | one block |
|---|---:|---:|
| blocks of the heap | 4 **M** | 1 **M**, 0 in the pico library **M** |
| bytes it holds, its list 745 | 1,183 **M** | 1,097 **M** |
| bytes of a row, its place in the order by key counted | 14 **R** | 12 **R** |

## 2. The block

`shared_key_ids::block`: a head of 64 bytes (the holders' count, the door, the lengths), the rows,
the text, and what a document states beside its list. One count, one block, given back by the last
holder.

- The caller that reads a dictionary says where its block is taken (`BlockDoor`). The pico library
  answers with a place of its own region (`Kind::Dictionary`), one for the process, of the most
  entries a build admits (12,352 B at 256): memory no counted pool of the program's is laid in. A
  second dictionary, a wider one, and a program that states its own counts take the heap's.
- An entry's place among the rows does not change while the dictionary is held (`place_of`,
  `entry_at`), so a link that read an id once reads the entry by its place.
- The text is the document's list, or the whole document around it (`keeping`): the same document
  handed again is known by one comparison of its bytes (`of_document`), with the rows its reader
  kept of the rest (`stated`).

## 3. The steps

| Step | What it does | What goes |
|---|---|---|
| KI-1 (landed, 98fd073e542) | one dictionary a process, known by its list | a dictionary for each session |
| KI-2 (landed, bb552e4492a) | the last holder lets go of it, its rows taken at once | the reference the process kept |
| KI-3 (landed, 01ea6b82028) | an entry read by its place | the search of a link that remembers |
| KI-4 (this) | the one block, its place in the pico library | `Arc<KeyIds>` and `SharedKeyIds`, the text, rows and order of their own, the weak reference of the live dictionary |
| KI-5 | the rows in the order of (length, bytes), and the text between two values stepped over where it is the row before's | the order by bytes, a member's name read again in each row |
| RL-10's step on KI-4 | a document known whole | the second session's reading of its document |

## 4. Whether the cells win

The targets are the reference's in the same form. A dictionary's first reading is KI-5's, the second
session's document RL-10's.

| cell, profile | wz at 98fd073e542 **M** | target **M** |
|---|---:|---:|
| prepare, first session, one thread | 70,992 | 61,163 |
| prepare, first session, several | 71,134 | 64,888 |
| allocations of the first session's reading | 4 | 0 |

The replacement is finished when both prepares are under their targets, no block of the heap is
taken by a session's opening for its dictionary, and an image built without `shared-key-ids` is
the image it was.
