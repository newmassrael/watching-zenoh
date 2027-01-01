# What a session knows of its group's tokens

A session of a multicast group keeps a copy of the tokens each member declares. This page says how the
copy is kept right, what the group is asked for it, and in what form. The tests cite its rows and rules
by number. The models are in [`docs/formal/group-tokens`](formal/group-tokens/README.md).

A member writes what it declares, and numbers each frame that says so. What it says is a **record** of
its state, its answer to an ask is a **picture** of it, and this session's rows are a **copy**. Where no
number of the record is missing the copy goes on from it. Where one is, one picture replaces it.

Each row says two things apart: whether the member **confirmed** the token since the last hole, and
whether the program **was told** it alive.

## Rows

What happens, and what is done with the rows of the member it is of.

| Row | What happens | What is done |
|---|---|---|
| 1 | A hole: a frame, or a JOIN's number, shows that one is missing | None is confirmed any more; the member is to be asked for |
| 2 | The member is back in the life it was in | What its loss told gone is told alive again, before it answers; the member is to be asked for |
| 3 | A member is met, or met again, and which life it is in is not known | None is confirmed; what an earlier life said ends as row 11 says; the member is to be asked for |
| 4 | The time to ask has come | The group is asked, as the rules below say |
| 5 | The member says a token, in an answer or by itself | It is confirmed, and told alive where it was not |
| 6 | The member takes a token back | It is told gone, and its row is let go of |
| 7 | An answer to the last ask ends, known to be whole | What it was asked for and did not say is told gone |
| 8 | An answer to the last ask ends, not known to be whole | Nothing is told gone; the ask is over |
| 9 | An answer to another ask ends | Nothing |
| 10 | The time to answer is over | The group is asked again, further apart each time |
| 11 | The time an earlier life had is over | What that life said and this one did not is told gone |

One node may stand at two addresses. The end of one of them is no end of the node: what it declared
stays, and is asked for as row 1 has it. It is told gone with the last address. A node that opens its
transport anew says nothing of the address it left, so each of a few it was met at stands until its
lease is over; past those the one it was heard at least lately ends.

## Rules

1. **Harm is the form's.** Every node of the group hears an ask, those not met yet among them, so the
   form is chosen for all of them and not by who is known to be there.
2. **Tokens that stand are asked for in one form.** The key is declared under a number no list of keys
   holds, the Interest names it by that number, and the number is taken back, in one frame
   (`wz_session_core::group_ask::KeyedAsk`). A node that names its keys by a list stops sending for
   good on an ask that spells its key or names none. The tests hold each datagram a session sends its
   group to this form.
3. **The group is asked for `**`** as the session joins, where a liveliness subscriber hears it, and
   where a member may have said something of its tokens unheard (rows 1 to 3). A key with a chunk that
   begins with `@` is asked for beside it, as no wildcard stands for such a chunk.
4. **A program asks for its own key.** A liveliness subscriber that wants the history asks once, as it
   is declared, and so does a get. A subscriber that wants none asks nothing. No ask of tokens is held
   by a member, so none is ended, and none is said again as the session joins again: rule 3 has asked.
   A get is asked once more, by the same id, where a member that owes it its answer is met anew, at
   another address or in another life (row 3): that member drops what it is sent until it hears a JOIN,
   so the ask goes behind the JOIN its own is answered with. A member that ended its answer before owes
   none, and nothing of a second one is handed. What a get is owed is kept by the node, whichever of its
   addresses it speaks from. A slow member has nothing asked again.
5. **Beside it, each member is asked to say its own again** (`interest_build::TOKENS_AGAIN`). Only a
   node of this crate reads that ask, so the end of an answer to it is always whole.
6. **A node that begins is asked for by rule 5 alone.** It is met by a JOIN that states that it sent
   nothing, and says its own as it opens, so while no number of its is missing from there on, nothing
   of it is unheard. Nodes of zenoh-pico count their tokens
   from one and hold those of others by that number alone, so the answers of two of them to rule 3 have
   a third open its transport anew. Asked for as it begins, it would do so without end.
7. **An answer is known to be whole** where it is one to rule 5, or where the member said a token in
   answer to rule 3 in the life it is in. A node that names its keys by a list ends its answer to rule 3
   with no token though it holds some, in the same bytes as one that holds none.
8. **A number said again shows another life.** A JOIN that states what the one before it did is the first
   word of a life begun again, or came late. The frame behind it says which: a node says no number twice
   in one life. Until one comes the member is held to go on, and nothing of row 11 ends.
9. **What a member may have taken back unheard stands** until it says so, its answer is whole, or its
   life ends. No rule keeps both every token that stands and none that was taken back, for a member
   that never answers whole.
10. **Subscribers and queryables that stand are asked for in the form of rule 2 too.** At an ask for them
    on no key a node that names its keys by a list declares what it holds to the whole group by numbers of
    the list, and a zenoh-pico opens its transport anew at each number it was not told. On `**` by a number
    it declares nothing. What lies on a key with a chunk that begins with `@` is asked for on the key of
    each write filter that counts it, and what no ask was for stands until its node says so. The keys the
    members number are asked for alone ahead of it, where this session reads them.
11. **The asks of one turn leave behind a JOIN in its datagram.** A zenoh-pico that opened anew lost the
    JOINs it heard before with the keys it was told, and answers no node it heard no JOIN of.

## What stays open

A member of zenoh-pico that takes its last token back unheard, and never said one in answer to rule 3,
ends that answer as a node with a list does. Its token stands by rule 9 until its life ends. Asked for
`**` once as its first token stands it would show what it says, but each such ask has the third node of
rule 6 open its transport anew, with nothing lost, and tell its program that tokens that stand are gone.

To be measured, before it is made a rule: the same ask on the key of that one token. It has said again
what the group just heard, which a node that holds tokens by their number alone takes for the one it has.
It is not to be made where two nodes are known to give one number to two keys.

The ask of rule 3 after a loss does that harm still, at each ask. It is made where a member may have
said something unheard, and again, further apart, until that member ends its answer (row 10). A node that
begins again at it has none made for that (rule 6).
