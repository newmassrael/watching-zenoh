# One walk of the config's document (DR)

Status: a structural replacement, designed 2026-12-27 in five steps, DR-1 to DR-5. DR-2, DR-3, DR-1
and DR-5 are built; DR-4 was judged and is not taken (section 5).
Family `open-close`. The figures marked (M) are read from the line tables of a first session's
prepare under a profile at `c25880f5e96`; those marked (E) are estimates, and no step is measured
on its own here.

## 1. The reading

The document `zext_config_apply_document` is handed, and the doors beside it, take 340 code lines
of a first session's prepare with one thread and 321 with threads (M):

| part | one thread | threads | after (E) |
|---|---:|---:|---:|
| the door, and the keeping of what was read | 52 | 56 | 12 |
| the check that the text is UTF-8 | 6 | 5 | 6 |
| the walk of the objects | 74 | 58 | 21 |
| the reading of a token | 38 | 38 | 17 |
| the names, and the places of their values | 18 | 13 | 11 |
| the dictionary of key ids | 88 | 90 | 21 |
| the config's other doors | 64 | 61 | 34 |

Three things repeat. The names a document states are looked up by five bodies over four forms of
table. Each member of `zext` opens its own object, reads its own names and steps over its own
commas. And what was read is moved four times: into the document's rows, into the composed
snapshot, into the kept document, and into the policies of the open.

## 2. The structure

- **One table form and one search** (DR-2). A table of ids is an array of `IdAt` (where the id lies
  in one text, its length, its row) in the order of `id_order`, and `id_order::place_of` is the
  only body that looks an id up: a policy, a limit, a profile, a member of an object.
- **One loop** (DR-3). `Walk::read` reads the members of every object of the table, the objects of
  policies and of limits among them. A member of one word or one whole number is handed to the
  document's reader as it was read, so what a value may be is one `match` and no reader opens an
  object of its own. Every refusal leaves the loop by its one exit.
- **One composition** (DR-1). A config holds the values its doors and its document state and two bits
  a policy for which of them did; no door composes a snapshot. The open composes them once over the
  profile in force and holds what it composed in its reading, and a config that states no policy
  points it at the image's row of its profile. What a document states apart from its rows is one
  value of plain words, kept for the next config and stated again by one copy. The text of a
  document lies already where its dictionary or its config's place is, so no block is made for it.
- **The dictionary by the same loop** (DR-4), only where its instructions and its lines both fall. They
  do not: section 5.
- **One body for the config's doors** (DR-5): `config::stating` takes a loaned config, refuses a null
  one and a null handle, and runs what the door states on the config's own state; a door is that
  statement alone, and its refusal is the door's code. An open runs the doors its program calls and
  no other, so what this gives an open is a few lines (E, 2 to 6); what it gives the image is one
  check where each door had its own.

## 3. The steps

| step | what goes |
|---|---|
| DR-2 | `PolicyEntry::place_by`, `order_by_id` and `id_bytes`; `LimitEntry::place_by`, `place_in` and `order_by_id`; the walk of `Profile::find`; `Table::members` and `Table::name` of the members' table; `halve`, `order_of` and `comes_before` of `id_order` |
| DR-3 | `Walk::read_node` and `Walk::read_members`; `read_version`, `read_transport`, `read_profile`, `read_owned_address`, `read_policies` and `read_limits` |
| DR-1 | `StatedPolicies::start_from` and `document_past_doors`, the snapshot composed as each member is read; the members of the kept document moved one by one; the open's second place for the policies of a session its program steps |
| DR-4 | not taken: the row reader `json5_rows::read_more_rows` stays |
| DR-5 | `config_policy::amend` and `key_ids::state_of`; the null check and the cast of the config's handle in each door over a config |

## 4. What it does not reach

The sum after the five steps is 122 lines (E), 22 above the 100 the cell asks of this part: the
doors a program calls are more than ten, and each is a line at the least. The other lines of a
first session's prepare are the open's own and are counted in `reloc-free.md` 7.3.

## 5. Why the dictionary keeps its row reader (DR-4)

The document measured lists 23 key ids (M). The row reader steps over what lies around the two values
of a row by its bytes, where the row is written as the one before it: 267 instructions a row, 6,145
in all (M). The document's loop would read the same row by its tokens: each of its two names lexed
(72 instructions, M) and looked up, its brace and its two commas each a token. That is about 100
instructions a row more, 2,300 in all (E), for about 30 code lines fewer (E). The step was to be taken
only where both fall.

What is left of section 1's estimate without it: the dictionary keeps the lines of its reader, and the
sum after the steps is about 150 in place of 122 (E).
