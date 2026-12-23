# The all-doors DLL by capability, and the steps that take it back, 2026-12-14

The all-doors DLL is `wz_capi_pico` for x64 Windows as `configs/profiles/host-peer-ext-admin.conf`
builds it (`scripts/lib/ship_image.py`). It was linked with every capability and again with one
capability off at a time, at one tree whose code section is 1,767,921 bytes, and the two symbol
tables of each pair were compared body by body. What a capability costs is the difference of the
two code sections. Turning one off turns off those that imply it, so two capabilities' costs
overlap and do not add up.

## 1. What each capability costs, and the bodies that hold it

| step | capability and what of it | bytes now | aimed at |
|---|---|---:|---:|
| cap-D | `link-history-gate`: the subscriber's watch of the faces | 3,317 | 0 |
| cap-D | `shared-key-ids`: the dictionary of a document judged twice | 1,908 | 0 |
| cap-A | the four write doors, `publication-options` and what it implies | 9,363 | 3,311 |
| cap-B | `link-history-gate`: the gate beside each walk that picks faces | 4,622 | 1,164 |
| cap-E | `publication-targets`: a put to a set of nodes, and the judging of it | 11,526 | not read |
| cap-C | `link-history-gate`: the publisher's own table of gates | 3,205 | 1,605 |
| cap-F | `shared-key-ids`, `key-wire-forms`: the key's forms and the member's readers | 27,164 | 23,281 |
| cap-G | `link-report` and `publication-fallback`: a get's and a write's report, and the groups a write falls back to | 6,624 | 3,312 |

Two steps both reach 768 of the bytes, so the aims do not add up either. They are read off
the symbols: the bytes of the bodies a step deletes or makes one of, less what the one body it
leaves holds. They were read in the form where the session's faces share one send lock; the
package has since turned `face-send-places` on, which replaces bodies cap-B and cap-E name.
cap-E was aimed for sending without the promises, which that form does not allow (section 2). It
took 812 bytes of the all-doors DLL's image on the tree it landed on. cap-C and cap-F were measured
together and not apart: 8,140 bytes of the image, 8,336 less of code and 196 more of constants,
with the memory unmoved. cap-G's row was read later, on a tree whose code section is 1,699,041 bytes
with both its capabilities on and 1,692,417 with both off. It took 3,468 bytes of the image, 3,440
of them code, with the memory unmoved.

## 2. The steps

**cap-D.** The subscriber's gate reads one thing of a face, its node, and watched the faces by
their snapshot, which keeps a second delivery of every event in the image with it. It watches the
faces by their rows, as the doors beside it do, and answers a face at its last row. The reader of
the document's `zext/key-ids` member checked its dictionary and then had `KeyIds` check it again
as it made it; the making is the one check.

**cap-A.** Each write door read its own options struct through a generic body the compiler inlined
whole, with the end of the write beside it. A publisher's two structs and a delete's lie the same,
which a constant assertion holds member by member, and a put's is wider by its set of links: one
body reads either form. The reading of a struct the program sizes, which every door of the library
with such a struct carried, is one body too.

**cap-B.** `Session::faces_reached` reads once, under the take that decides a put, the faces the
put goes to. The bodies that judge or send the same put after it read that set, and the gates are
asked in that one walk.

**cap-E.** A put to a set of nodes asks every link for room, keeps what each promised and sends
under the promises. With one send lock for the session the asking and the sending share the take
they are made under, and the send could be the ordinary one over the faces already picked. With a
send place for each face they do not: another thread's put takes the places between the two, and a
put sent without its promises then finds no room, which `tests::put_targets` holds by making such a
put there. The promises stay, and the walk of the faces that asks and the one that sends are one
body.

**cap-C.** A publisher's gates and a subscriber's are rows of one kind of table, 8 of them in the one
and 10 in the other, and the length was the type's, so the image held the rules of the table twice.
The rules are written on the rows as a slice and both tables are judged by one body. What a program
sees was unchanged by it. A second link to a node then closed the first as well, at both ends,
and what the first carried meanwhile was lost: a publisher's gates have since been the links', and
a subscriber's, which are the nodes', are left as they stand by a link that joins another.

**cap-F.** The readers of the document's members that are lists of rows (`zext/key-ids`, the groups
and the links of entities) read a row by a table of its members in one body
(`wz_session_core::json5_rows`), and a get's key, a filter's Interest and a liveliness
subscriber's are named on a link by one door.

**cap-G.** A get's walk of its faces, its write and the hold after it each worked out what became of
a leg and wrote it into the report, and a write's walk did the same beside them. The walk now notes
a leg by the body a write's uses, and the request's message settles it where its link answers. The
report's counts lie in the program's struct from the door's read of it on, so no door writes them
back. The groups a write falls back to are judged in the one walk that judges every put's, and the
four write doors hand what their options state to one body, which sends it and answers.
