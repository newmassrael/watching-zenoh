------------------------- MODULE GroupMemberNumbers -------------------------
(***************************************************************************)
(* What a JOIN says of the life its node is in, of a node that says no     *)
(* number of its life, by the numbers held at the addresses it was heard   *)
(* at: the rule of sources/algorithms/member_life.scxml and                *)
(* member_join_was.scxml, whose answers the other modules take as given.   *)
(* The rule is written here again, on a small ring, and against it what    *)
(* was the case.                                                           *)
(*                                                                         *)
(* A node says from two addresses. Most go by one count, whatever address  *)
(* they say from, and go from one to the other as they please. A node of   *)
(* zenoh with two links to the group counts at each apart, from any        *)
(* number, and says a word at either or at both (CountsApart). None says    *)
(* which of the two it is.                                                 *)
(*                                                                         *)
(* Back at an address, a node goes on there (StandsOn) or began again      *)
(* (EndsSeen). The number held there tells of neither alone: of one count  *)
(* the number at the other address is the later one, and one behind that   *)
(* began again (LastRead). Of two counts it says nothing (CountsTold), and *)
(* of two that lie near one another the one that went on at its own        *)
(* address tells that by itself (CountGoesOn).                             *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   A node says a JOIN ahead of all else of its life.                     *)
(*   What is heard comes in the order it was said in.                      *)
(*   A life says fewer than Near words, as a row is kept no longer.        *)
(*   A life that begins at any number begins at none near one that is      *)
(*     held (Chance): on a ring of 28 bits it does once in 2048.           *)
(***************************************************************************)
EXTENDS Integers, FiniteSets

CONSTANTS
    Size,         \* the numbers of the ring
    Near,         \* how far a node counts while its row is kept (member_near.scxml)
    Starts,       \* the numbers a life may begin at
    CountsApart,  \* the node counts apart at each address
    Chance,       \* a life may begin near a number that is held
    Lives,        \* the lives of the node (bounds the exploration)
    Says,         \* the words of a life (bounds it)
    Losses,       \* the words of a life that are lost (bounds it)
    LastRead,     \* back at an address, the number held at the last is read as well
    CountsTold,   \* but only where the two lie as near as one count leaves them
    CountGoesOn   \* and only where the number held there did not go on by itself

Addresses == {1, 2}
Ring == 0..(Size - 1)

VARIABLES
    count,   \* the next number of the node, by address: the same at both where it has one count
    life,    \* the life the node is in
    joined,  \* it said a JOIN in it
    row,     \* what is held of each address: the number heard last, and the one its JOIN stated
    last,    \* the address the node was met at last, 0 before it is met
    says, losses,
    of,      \* history: the life the number held of each address is of
    held,    \* history: the life the last JOIN heard was of
    read     \* history: how the JOIN heard just now was read, and what was the case

vars == <<count, life, joined, row, last, says, losses, of, held, read>>

None == [heard |-> -1, stated |-> -1]
NotRead == [verdict |-> "none", back |-> FALSE, goesOn |-> FALSE, own |-> FALSE, on |-> FALSE,
            past |-> FALSE]

-----------------------------------------------------------------------------
\* The rule.

Past(to, from) == (to - from) % Size

\* member_life.scxml
Life(sent, r) ==
    LET ahead == Past(sent, r.heard)
        behind == Past(r.heard, sent)
        since == Past(sent, r.stated)
    IN CASE ahead = 1 -> "same"
         [] ahead > 1 /\ ahead <= Near -> "missed"
         [] behind <= Near /\ since > 0 /\ since <= Near -> "same"
         [] OTHER -> "unknown"

\* Past all that is held of the address. A life states the number it begins at first.
WentOn(sent, r) == sent # r.stated /\ Past(sent, r.heard) \in 1..Near

OneCount(a, b) == Past(a.heard, b.heard) <= Near \/ Past(b.heard, a.heard) <= Near

\* member_join_was.scxml, of an address the node was not met at last; where it was, the number held
\* there is the only one.
Verdict(sent, at) ==
    IF row[at] = None THEN "new"
    ELSE IF /\ LastRead /\ last # at
            /\ OneCount(row[last], row[at]) \/ ~CountsTold
            /\ ~CountGoesOn \/ ~WentOn(sent, row[at])
            /\ Life(sent, row[last]) = "unknown"
    THEN "unknown"
    ELSE Life(sent, row[at])

-----------------------------------------------------------------------------
\* The node.

Beginnings ==
    {c \in [Addresses -> Starts] :
        /\ CountsApart \/ c[1] = c[2]
        /\ Chance \/ ~CountsApart \/ ~OneCount([heard |-> c[1]], [heard |-> c[2]])
        /\ Chance \/ \A a, b \in Addresses :
                row[b] # None => ~OneCount([heard |-> c[a]], row[b])}

Init == /\ row = [a \in Addresses |-> None]
        /\ count \in Beginnings
        /\ life = 1
        /\ joined = FALSE
        /\ last = 0
        /\ says = 0
        /\ losses = 0
        /\ of = [a \in Addresses |-> 0]
        /\ held = 0
        /\ read = NotRead

Join(at) ==
    LET sent == count[at]
        verdict == Verdict(sent, at)
        ahead == Past(sent, row[at].heard)
        moved == verdict \in {"new", "unknown"} \/ (ahead > 0 /\ ahead <= Near)
        before == (sent - 1) % Size
    IN /\ joined' = TRUE
       /\ row' = [row EXCEPT ![at] = [heard |-> IF moved THEN before ELSE row[at].heard,
                                     stated |-> sent]]
       /\ of' = [of EXCEPT ![at] = IF moved THEN life ELSE of[at]]
       /\ last' = at
       /\ held' = life
       /\ read' = [verdict |-> verdict,
                   back |-> verdict # "new" /\ last # at,
                   goesOn |-> held = life,
                   own |-> last # 0 /\ of[at] = life /\ of[last] = life,
                   on |-> sent # row[at].stated,
                   past |-> last # 0 /\ Past(sent, row[last].heard) \in 1..Near]
       /\ UNCHANGED <<count, life, says, losses>>

\* A word, said at one address or, of a node that counts apart, at both. One of a life that is not known
\* is not read.
Say(ways, lost) ==
    /\ joined /\ says < Says
    /\ lost => losses < Losses
    /\ LET heard == {a \in ways : ~lost /\ row[a] # None /\ Life(count[a], row[a]) # "unknown"}
       IN /\ row' = [a \in Addresses |-> IF a \in heard THEN [row[a] EXCEPT !.heard = count[a]]
                                        ELSE row[a]]
          /\ of' = [a \in Addresses |-> IF a \in heard THEN life ELSE of[a]]
    /\ count' = [a \in Addresses |-> IF CountsApart /\ a \notin ways THEN count[a]
                                      ELSE (count[a] + 1) % Size]
    /\ says' = says + 1
    /\ losses' = IF lost THEN losses + 1 ELSE losses
    /\ read' = NotRead
    /\ UNCHANGED <<life, joined, last, held>>

BeginAgain ==
    /\ life < Lives
    /\ life' = life + 1
    /\ count' \in Beginnings
    /\ joined' = FALSE
    /\ says' = 0
    /\ losses' = 0
    /\ read' = NotRead
    /\ UNCHANGED <<row, last, of, held>>

Next == \/ \E at \in Addresses : Join(at)
        \/ \E ways \in {{1}, {2}} \cup (IF CountsApart THEN {Addresses} ELSE {}), lost \in BOOLEAN :
                Say(ways, lost)
        \/ BeginAgain

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* A node back at an address in the life held is not read as in another, where the numbers held are
\* of that life.
StandsOn == read.back /\ read.goesOn /\ read.own => read.verdict # "unknown"

\* So of one that said a word there since its last JOIN there, however near its two counts lie.
CountsOn == read.back /\ read.goesOn /\ read.own /\ read.on => read.verdict # "unknown"

\* One that began again is not read as in the life held, unless by chance its number is one that
\* life would have come to.
EndsSeen == read.back /\ ~read.goesOn /\ ~read.past => read.verdict = "unknown"

=============================================================================
