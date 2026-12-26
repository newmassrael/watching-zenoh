# An encoding named at once and kept where the program holds it

Status: in progress, 2026-12-24.

Structural replacement EN. The cells it is for: an encoding made of a text and let go, one read as
its parts, a constant read as its parts, on the packaged C library.

## 1. What a text costs, body by body

Instructions of `z_encoding_from_substr` of `application/json;utf-8` and the drop of what it made,
counted with callgrind on the packaged library of `a7f89afbc80` and on zenoh-pico's own library
(`vendor/zenoh-pico/src/api/encoding.c` @ `static uint16_t _z_encoding_values_str_to_int(`), whose build
differs. The last column says which step ends it.

| work | wz | zenoh-pico | ended by |
|---|---:|---:|---|
| each name of the table proved UTF-8 again (`core::str::from_utf8`) | 843 | 0 | EN-1 |
| the names compared in turn, six of them | 216 | about 250 | EN-1 |
| the text split and the encoding stored | 176 | about 90 | EN-2, in part |
| a slot of the pool taken and written | 235 | about 180 | EN-2 |
| the drop | 287 | 122 | EN-2 |
| in all | 1,763 | 658 | |

The same work on the nostd image, which has no thread but the caller's: 1,554 before, 622 after EN-1,
248 after EN-2.

The last name of the table took 8,940 in all of its making, against 2,147. Reading an encoding as its
parts took 290, 92 of it the proof of one name and 22 a copy of the struct written; a constant, 222.

## 2. EN-1: a name found at its place

The table of names is made when the library is compiled, of `&str`, so its bytes are text; every reader
of an encoding wants bytes. `PackedNames::bytes` hands them with no proof, and a test reads each
name back as text.

| form of the search | names compared for `application/json` | table, bytes |
|---|---:|---:|
| the names in turn (zenoh-pico's) | 6 | 0 |
| the names in turn, the length asked first | 2, and 53 ends read for the last name | 0 |
| a place reckoned from a name's last eight bytes and its length | 1, whatever the name | 128 |

The third is taken. The compiler makes the table by a `const` and refuses two names at one place. A
text that is no whole name is compared with each in turn, since zenoh-pico finds the first name a text
begins; no name of the table begins one before it, so a whole name is the first name it begins.

A struct a door writes into the program's memory was laid on the stack and copied by a call. It is
written where the program holds it, and only a program's shorter struct is copied.

Deleted: the walk over every name as text in `lookup_id`, the proof of a name in `rendered_parts_in`
and `parts_of`, and the second reading of an encoding's text in `hint_from_str_in`.

## 3. EN-2: a short schema in the encoding's own words

An owned encoding is five words, as the C header sizes it: the handle and four words nothing reads. An
encoding with a schema of five bytes takes a slot with room for 255 from a pool under a lock and gives it
back at its drop. A schema that fits the four words lies in them instead: up to 32 bytes on a target of
64-bit words, 16 on one of 32-bit words. A longer one keeps its slot, and the handle its address.

The handle word says which:

| the handle word | what the encoding is |
|---|---|
| zero | the null encoding |
| bit 0 clear | the address of a state: a slot of the pool, or a sample's, reply's or query's own state |
| bit 0 set | here: bits 1 to 16 are the id, then where the schema splits (section 4) and, last, its length, 0 for none |

A well-known constant is the third with a length of 0, the word it has now. No state lies at an odd
address, and the bits, 29 of them on a target of 64-bit words and 27 on one of 32-bit words, fit a word
of either width.

What each way of handling an encoding does with the two forms:

| the program | a schema here | a schema in the pool | zenoh-pico |
|---|---|---|---|
| moves it (`z_encoding_take`, `z_take`) | the five words go to the new place, the old one is null | the same | the same |
| hands it to a call (`z_move` in options) | read where it lies for the call, let go at its end | the same | the same |
| clones it | five words of its own | a slot of its own | an allocation of its own |
| takes it from a loan | the five words go, the source is null | the same | the same |
| sets its schema | written over in place, or a slot when it is too long | written over in its slot | freed and allocated again |
| drops it | the id kept, the schema gone | the same, the slot given back | the id kept, the schema freed |
| drops it again, or a null one | nothing | nothing | nothing |
| checks a null one | null: the handle word is zero | the same | the default id and no schema |
| copies the struct by `=` and drops both | two values, each its own | the slot is given back twice, refused unless another encoding took it meanwhile | a double free |
| copies the struct by `=` and drops one | the copy stays whole | the copy reads a slot given back | a read after free |
| moves the struct while it holds a loan of it | the loan is of the old place | the same | the same |

The one promise that narrows is wz's own: `zext_encoding_get_parts` hands the address of the schema,
which outlived a move of a pooled encoding. The header said it is valid while the encoding is; it
says while the encoding lies where it was read, which is what zenoh-pico's own loan of it is.

A call reads a moved encoding with a schema where the program holds it and lets go of it at its end, as
zenoh-pico's `z_put` does; no stack holds the five words. One of no schema is taken as its word, the
program's struct null at once: a message that states a well-known encoding then opens no form and lets go of
nothing after the send. The three doors every message of an encoding passes answer such a one from its
word too: the clone copies the words, and the equality a callback asks compares the ids and no bytes.

Deleted: `OwnedEncoding::Held`, `HandleWord`, `encoding_held`,
`held_by`, and the second making of an owned encoding in the schema's setter.

## 4. EN-3: where a text splits, kept from its making

`zext_encoding_get_parts` reads a text whose MIME the table does not name as the bytes before its first
`;` and those after it. The maker of the encoding looked for that `;` once, and the door looked for it
again at every read, a byte at a time. The place is now a part of the encoding:

| the encoding | where the place is kept | when it is written |
|---|---|---|
| held here | the handle's bits between the id and the length | as the encoding is made of a text |
| in a slot of the pool | the state's fourth word, zero until now | the same |
| a sample's, a reply's or a query's own state | the same word | at the first read, by the door |
| one whose schema was set apart, held here | nowhere, zero | the door looks at each read |

Zero is a place nobody looked for, so the receive writes nothing and looks at nothing. No struct grows:
the bits and the word were there. Two threads that read one received encoding for the first time both
look and write the same word, which is an atomic one of the relaxed order.

The door writes the parts where the program holds its struct, and makes no copy of them on its stack.

Deleted: the splitting of a schema byte by byte in `parts_of`, and the copy of the parts for a struct of
this build's size.

## 5. EN-4: the name alone

`zext_encoding_name` answers the text of the id and nothing else: the handle's word, one read of the
table of starts. The table keeps where each name starts in place of where it ends, and in a build with
the capability a zero byte after each, 53 bytes.
A build without it has neither the byte nor the function.

## 6. ET: a text made and let go

| step | before | after |
|---|---|---|
| ET-1 | a schema copied into the encoding's words by a call of `memmove`, one of no byte too | one of no byte not copied, one of four to eight by its first and its last four, a longer or shorter one by the call |
| ET-2 | the one name a text may be compared by a call of `memcmp` | by words of eight bytes, and the last eight |
| ET-3 | a drop reads the encoding as a view of its id and schema | the handle's word alone, or the id of the state |

## 7. What the steps are to come to

The instructions of a cell of the measured matrix, the program that asks included. The first two columns
are measured, on main `821653940d6`; the last is counted off the code, plus or minus a fifth, until the
measuring lane reads it.

| cell | wz | zenoh-pico | wz after |
|---|---:|---:|---:|
| encoding-name, asked by `zext_encoding_name` | 180 | 78 | 76 |
| encoding-parts | 250 | 154 | 130 |
| encoding-text | 293 | 262 | 239 to 245 |
| encoding-join | 304 | 303 | 250 to 254 |

## 8. ET-4: made and read with no call

What section 7 counted came short: at `e9f28af64ac` encoding-text is 278 against 262 and encoding-parts
164 against 154, read instruction by instruction with callgrind, our caller of 28 and 27 among them.

| where the instructions go | encoding-text | what ends them |
|---|---:|---|
| `store_split` called with the encoding in memory: the call, its registers saved, the encoding written and read, the length asked twice | about 26 | a schema the words hold is written there by `z_encoding_from_substr` itself |
| registers saved for the ways a text seldom goes | 14 | those ways are one body the door ends in, handed what the door read |
| the struct nulled before it is written | 5 | nulled where it is refused |
| a name's bounds, taken from the next name's start | 9 | a name's length lies in the six bits its start leaves of the entry, so a name is one entry and one bound and the table is no byte more |
| the last word of a name compared twice | 6 | the words before it alone |
| the drop: the words after the handle cleared, the default id told by a range | 6 | the handle's word alone, and nothing for an encoding of no schema |

| where the instructions go | encoding-parts | what ends them |
|---|---:|---|
| registers and a struct on the stack for a program's shorter struct | 14 | that way is a body of its own the door ends in |
| the handle read again, and asked again which form it is, for the split | 6 | the id, the schema and the split read once |
| a name's bounds, as above, and whether its place is null | 9 | as above |

Counted off the code, plus or minus a tenth: 200 for encoding-text and 135 for encoding-parts. The
measuring lane reads both.

Deleted: `split_of`'s first reading of the handle, the second search of a name in `lookup_id`'s body
beside the first, and the null written before every encoding made of a text.
