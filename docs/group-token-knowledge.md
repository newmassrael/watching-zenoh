# What a session knows of its group's tokens

A session of a multicast group keeps a copy of the tokens each member declares. This page says how the
copy is kept right, what the group is asked for it, and in what form. The tests cite its rows and rules
by number. The models are in [`docs/formal/group-tokens`](formal/group-tokens/README.md), and the
judgement itself is `sources/session/proposed/group_member.scxml`, which the engine runs.

A member writes what it declares, and numbers each frame that says so. What it says is a **record** of
its state, its answer to an ask is a **picture** of it, and this session's rows are a **copy**. Where no
number of the record is missing the copy goes on from it. Where one is, one picture replaces it.

Each row says three things apart: whether the member **confirmed** the token since the last hole, which
**life** of the member said it, and whether the program **was told** it alive.

## Rows

What happens, and what is done with the rows of the member it is of.

| Row | What happens | What is done |
|---|---|---|
| 1 | A hole: a frame, or a JOIN's number, shows that one is missing | None is confirmed any more; the member is to be asked for |
| 2 | The member is back in the life it was in | What its loss told gone is told alive again, before it answers; the member is to be asked for where a number of its is missing |
| 3 | A member is met, or met again, and which life it is in is not known | What stands is confirmed no more and ends as row 11 says; the member is to be asked for where it sent something before |
| 4 | The time to ask has come | The group is asked, as the rules below say |
| 5 | The member says a token, in an answer or by itself | It is confirmed, and told alive where it was not |
| 6 | The member takes a token back | It is told gone, and its row is let go of |
| 7 | An answer to the last ask ends, known to be whole | What it was asked for and did not say is told gone |
| 8 | An answer to the last ask ends, not known to be whole | Nothing is told gone; the ask is over |
| 9 | An answer to another ask ends | Nothing |
| 10 | The time to answer is over | The group is asked again, at one, three and nine eighths of the member's lease past the first ask, and then no more till the next hole; a member known to answer whole is asked on, one, two and four leases past the last ask each time and every eight from there on |
| 11 | The time an earlier life had is over | What that life said and this one did not is told gone |
| 12 | The member names a key by a number of this session's list, and nothing shows that it holds the list | That word is dropped and counted, and the ask rows 1 to 3 have made of the member is for its keys too. By something declared or taken back so none is confirmed any more, as in row 1; by a value no row changes |

One node may stand at two addresses. The end of one of them is no end of the node: what it declared
stays, and is asked for as row 1 has it. It is told gone with the last address. Where the node may have
begun a life at the other address, nothing is asked: what it said at the one that ended is of the life
before, and row 11 ends it. A token said from an address that is not the one the node was met at last
may be of that life too: it is held as one of it, and one confirmed before stays so. A node that opens
its transport anew says nothing of the address it left, so each of a few it was met at stands until its
lease is over; past those the one it was heard at least lately ends.

The end of the session's own link says nothing of a member: what it declared is told gone as the
member's own lease ends, and stands where the session joins again within it. A session whose policy
`token-end-on-link-loss` is `at-once` has each member end with the link, as zenoh-pico does, and tells
what it declared alive again as the member is heard (row 2).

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
   begins with `@` is asked for ahead of it by a datagram of its own, as no wildcard stands for such a
   chunk, and the group may lose that one alone. A member answers in the order it is asked, so the end of
   its answer to `**` is the end of all where it ended its answer to each of those, and of none else.
4. **A program asks for its own key.** A liveliness subscriber that wants the history asks once, as it
   is declared, and so does a get. A subscriber that wants none asks nothing. No ask of tokens is held
   by a member, so none is ended, and none is said again as the session joins again: rule 3 has asked.
   A member that ends no answer to a subscriber's ask in its time is asked by rule 3.
   A get is asked once more, by the same id, where a member that owes it its answer is met anew, at
   another address or in another life (row 3): that member drops what it is sent until it hears a JOIN,
   so the ask goes behind the JOIN its own is answered with. A member that ended its answer before owes
   none, and nothing of a second one is handed. What a get is owed is kept by the node, whichever of its
   addresses it speaks from. A slow member has nothing asked again.
5. **Beside it, each member is asked to say its own again** (`interest_build::TOKENS_AGAIN`). Only a
   node of this crate reads that ask, so the end of an answer to it is always whole. Each token of the
   answer names the ask, as the answer to rule 3 does, so its loss is no change that rule 10 counts: one
   ask would have every member's count grow, and each lost answer to it be asked for again.
6. **A node that begins is asked for by rule 5 alone.** It is met by a JOIN that states that it sent
   nothing, and says its own as it opens, so while no number of its is missing from there on, nothing
   of it is unheard. Nodes of zenoh-pico count their tokens
   from one and hold those of others by that number alone, so the answers of two of them to rule 3 have
   a third open its transport anew. Asked for as it begins, it would do so without end.
7. **An answer is known to be whole** where it is one to rule 5, where the member's JOINs say which life
   it is in (rule 10), or where it said a token in answer to rule 3 in that life. A node that names its keys by a list ends its answer to rule 3
   with no token though it holds some, in the same bytes as one that holds none.
   None is whole some word of which was dropped while it was asked for. A late frame of the life before
   takes the numbers up to its own from a node that says no life, so the words the node says by those are
   dropped, and the end of an answer may be read with nothing ahead of it. A word that came twice is
   dropped alike, so a dropped one counts only where numbers were passed over and no end was read since.
   The turn is then made again, as row 10 has it.
8. **A number said again shows another life.** A JOIN that states what the one before it did is the first
   word of a life begun again, or came late. The frame behind it says which: a node says no number twice
   in one life. Until one comes the member is held to go on, and nothing of row 11 ends.
9. **What a member may have taken back unheard stands** until it says so, its answer is whole, or its
   life ends. No rule keeps both every token that stands and none that was taken back, for a member
   that never answers whole.
10. **A JOIN that says which life the member is in decides alone.** It says the number of that life and
    how many of its declarations it made or took back in it (extension `0x9`,
    `sources/codecs/join_life.scxml`): each one that names no Interest, those that found no link to go
    out on too, and none that names one, as an answer to an ask does. The key an ask of rule 2 declares
    and takes back is the ask's own: neither end counts it, or the two counts part and a declaration that
    is lost is hidden by them. For the same reason what was heard ahead of a JOIN and is read behind it is
    counted by that JOIN alone.
    - Another number is another life. What the member said up to its last JOIN is told gone at once, with
      no lease waited for. What it said since that JOIN may be of either life, and is asked for. A number
      it gave a key since then names none until it answers: what it sends by it is dropped and counted, as
      by the other life's key it would be told under one it was not sent on.
    - The number of the life before is of a JOIN that came late, and says nothing.
    - A count past the one heard is a hole, as row 1 has it: the member is asked for. With the same count
      a missing number took no declaration with it, and nothing is asked, but where an answer to a
      subscriber's own ask is still out (rule 4): no count tells of what an answer lost.
    - After another life was shown, a frame that does not carry the next number is read by no one until
      the next JOIN says which of the two it is of. A token said from an address the member was not met
      at last is not read either, and is asked for.
    - A member whose JOINs say none of it is judged by its numbers alone, as rules 6 to 8 have it.
11. **What is not confirmed is told to no program that comes after.** A subscriber's history, and
    a get where the copy answers it, read one mark of the row. A subscriber that was told of the token hears of it again only by its end,
    and one that came since hears of it as the member confirms it.
12. **Whose number it is, is shown.** A member that says no list may hold this session's all the same, and
    name its keys by the numbers of it, or number its own keys alike. So a session reads such a number by
    its list where the deployment says that the member holds it, or where the member itself showed it
    (`wz_session_core::peer_list`): it named a key so on its reliable channel, with nothing missing there
    since its first word, or since this session asked for its keys and it ended the answer. A number it
    had declared as its own would have been heard by then. What a hole leaves unknown, that ask alone
    tells.
    - The ask for its keys names no key and nothing beside them, and goes ahead of all else that is asked,
      in one frame with the first ask made. Where one of them was missed it is made again in the frame of
      the ask for the tokens on `**`, or of the one for the rest where none is for those: a member that ends
      either of the two in that frame has said each key it numbers. A node that names its keys by a list ends
      the second alone.
    - Where no subscriber hears tokens, the first such ask is for the keys and the rest a member declares.
      Once a word of a member that was asked so, or that something is missing of, is dropped again, the
      ask of rule 2 is made with it: rule 6 has its harm.
    - The end of the ask for the keys ends no row. It says that the keys were said, and nothing of what
      is said behind it.
    - A session with no list has no such doubt, nor does one each of whose members said its list or
      showed it. Every ask of rows 1 to 3 is for the keys all the same, ahead of the rest: a
      member says a number of its own once, and where that was lost no other word of it says it again.
13. **Subscribers and queryables that stand are asked for in the form of rule 2 too.** At an ask for them
    on no key a node that names its keys by a list declares what it holds to the whole group by numbers of
    the list, and a zenoh-pico opens its transport anew at each number it was not told. On `**` by a number
    it declares nothing. What lies on a key with a chunk that begins with `@` is asked for on the key of
    each write filter that counts it, and what no ask was for stands until its node says so or its life is
    over. The end of the ask on `**` is the end of a part of them only where the member ended its answer to
    each of those on a key apart too, as it is for the tokens. Each of the two parts ends by its own asks
    alone: one of the tokens' that was missed holds back what is told of tokens, and nothing of the rest.
    - The two asks on `**` are one message, that for the rest ahead of that for the tokens: the group loses
      both or neither. Apart, a member that missed the first alone would end the second, and with it the turn,
      and what it declared or took back unheard of the rest would be asked for no more.
    - A member that ends its answer to the rest and did not to one on a key apart missed that one. No end
      of its answer for the tokens is read in that turn either, so the turn is made again, as row 10 has it.
      A node that names its keys by a list ends no ask for the rest, so one it missed shows by nothing.
14. **The asks of one turn leave behind a JOIN in its datagram.** A zenoh-pico that opened anew lost the
    JOINs it heard before with the keys it was told, and answers no node it heard no JOIN of.
15. **The id of each of them says whose it is.** The group hears every answer under the id of its ask
    alone, so an end would be read as that of this session's own ask where another node's had the same.
    It has two names: a wz node of release 0.2.0 takes an ask of the one for its own and asks nothing
    itself, so that one is given only where the ask is for all of a kind and this session answers it as well.
16. **An answer longer than one datagram goes a datagram at a time.** A member's stack holds a few of them
    for its session and drops the rest, and an answer written at once is cut at the same place each time
    it is asked for again: the member would ask for ever and never hear the end. So each datagram of an
    answer waits for the group to read the one before it, and each member that answers draws for itself how
    long, as the members one ask is answered by begin together and hear nothing of each other's answers.
    An answer goes on behind the last datagram that left. What is asked while it goes on is answered from
    its beginning once it is done, as the member that asks may have lost what was said by then.

## What stays open

A member that names its keys by a list, says none, and ends no answer at all stays unread past the loss
of its first word, for its life: what it says is counted, and it is asked four times a lease. The
deployment says that it holds the list (`zext/key-ids/holders`), or this session never knows.

A member whose table has no row for this session hears no ask of it. What it declared and was lost on the
way, or took back unheard, is known once it has one, or says more that shows the loss and is asked anew,
and may be as late as row 10's longest wait.

A subscriber that asks for the history in the moment between the loss of a token's end and the next
number or JOIN of its member, which shows the loss, is told that token. No node knows better by then.

A member of zenoh-pico that takes its last token back unheard, and never said one in answer to rule 3,
ends that answer as a node with a list does. Its token stands by rule 9 until its life ends. Asked for
`**` once as its first token stands it would show what it says, but each such ask has the third node of
rule 6 open its transport anew, with nothing lost, and tell its program that tokens that stand are gone.

To be measured, before it is made a rule: the same ask on the key of that one token. It has said again
what the group just heard, which a node that holds tokens by their number alone takes for the one it has.
It is not to be made where two nodes are known to give one number to two keys.

The ask of rule 3 after a loss does that harm still, at each ask. It is made where a member may have
said something unheard, and as row 10 has it. A node that begins again at it has none made for that
(rule 6).
