---------------------------- MODULE GroupAskBeat ----------------------------
(***************************************************************************)
(* When a node of a group asks one member, and how soon that makes its     *)
(* copy right (level 2 of SCE ADR 0115, D2). A design: no build holds it   *)
(* yet. GroupMemberKnowledge says what is asked and what the answer does,  *)
(* with no clock; it takes as given that no cut shorter than the lease     *)
(* swallows a whole beat, which is what this module shows.                 *)
(*                                                                         *)
(* Time goes by ticks, one the window of an ask, which is an eighth of the *)
(* lease. The first ask is made as it is needed and starts a beat; the     *)
(* others are made at the marks of the beat, where one is still needed. A  *)
(* whole answer ends the beat; else it ends by its length, and the next    *)
(* ask needed starts another.                                              *)
(*                                                                         *)
(* A cut that begins as the first ask is out and ends as the last is lost  *)
(* must have been longer than the lease, so that the member came to be     *)
(* doubted and is asked as it is heard again. The member may be heard yet  *)
(* in the window of the first ask, so the last comes a lease and a window  *)
(* after the first (NoneSwallowed).                                        *)
(*                                                                         *)
(* A member known to answer whole is asked on behind a beat that had no    *)
(* answer, a lease past its last ask, and each time twice as far from the  *)
(* one before, up to eight leases (Apart). One with no row for the asker   *)
(* answers nothing for as long as it stands so, and is asked ever less     *)
(* (Thins). One that answers again is right within the longest of those    *)
(* times with nothing lost in it (InTime).                                 *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   A JOIN is said every JoinEvery ticks, whatever else is said.          *)
(*   The answer to an ask heard comes in the tick after it, all or none.   *)
(*   A lease that runs out in a tick is known before an ask is made in it. *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets

CONSTANTS
    Lease,      \* the ticks a member may be silent
    JoinEvery,  \* the ticks from one JOIN of it to the next
    Marks,      \* the ticks of a beat an ask is made at, 0 first
    Length,     \* the ticks of a beat
    Times,      \* how many times the wait behind a beat is told apart, each twice the one before
    Further,    \* an ask behind a beat waits for it, and begins no beat anew
    Bound,      \* the ticks with nothing lost in which the copy comes to be right
    Known,      \* the member is known to answer whole
    Answers,    \* it gives a whole answer to an ask it hears, or none to any
    Cuts,       \* the times the link is cut, for however long (bounds the exploration)
    Losses,     \* the JOINs and answers that may be lost beside (bounds it)
    Holes       \* the times a JOIN says a number is missing (bounds it)

VARIABLES
    link,    \* the group carries datagrams
    quiet,   \* the ticks since the member was heard
    stands,  \* it is held to stand
    next,    \* the ticks to its next JOIN
    state,   \* right, to ask, waiting or no way
    since,   \* the ticks since the beat began, or -1 where none runs
    past,    \* the asks made behind the beat, no more than Times
    rest,    \* the ticks since the last ask, no more than the longest of those times
    deaf,    \* the ask waited for was made into a cut
    made,    \* history: in which of the last ticks of a lease an ask was made
    clear,   \* history: the ticks since anything was lost or missing
    run,     \* history: the asks since the member was learned of anew, no more than are told apart
    cuts, lost, holes

vars == <<link, quiet, stands, next, state, since, past, rest, deaf, made, clear, run, cuts, lost,
          holes>>

Last == CHOOSE m \in Marks : \A n \in Marks : n <= m

\* The ticks from the last ask of a beat to the next, and from each to the one behind it: the last of
\* them from there on.
Apart == [i \in 1..Times |-> Lease * 2 ^ (i - 1)]
Longest == Apart[Times]

Least(a, b) == IF a < b THEN a ELSE b

Init == /\ link = TRUE
        /\ quiet = 0
        /\ stands = TRUE
        /\ next \in 0..(JoinEvery - 1)
        /\ state = "to ask"
        /\ since = -1
        /\ past = 0
        /\ rest = 0
        /\ deaf = FALSE
        /\ made = <<>>
        /\ clear = 0
        /\ run = 0
        /\ cuts = 0
        /\ lost = 0
        /\ holes = 0

-----------------------------------------------------------------------------
\* The link through a tick: up or down all of it, or changing after the JOIN said in it (falls) or
\* before that (rises).
Ways == IF link THEN {"up"} \cup (IF cuts < Cuts THEN {"falls"} ELSE {}) ELSE {"down", "rises"}

One(b) == IF b THEN 1 ELSE 0

Tick(way, joinLost, answerLost, hole) ==
    LET said == next = 0
        heard == said /\ way # "down" /\ ~joinLost
        comes == state = "waiting" /\ Answers /\ ~deaf /\ way = "up"
        back == comes /\ ~answerLost
        silent == IF heard \/ back THEN 0 ELSE IF quiet = Lease THEN Lease ELSE quiet + 1
        in == silent < Lease /\ (stands \/ heard \/ back)
        \* what became of the ask waited for, and what was heard makes of that
        answered == CASE state # "waiting" -> state
                      [] state = "waiting" /\ back -> "right"
                      [] state = "waiting" /\ ~back /\ since \in {Last, -1} -> "no way"
                      [] OTHER -> "to ask"
        beat == IF back \/ since = -1 \/ since + 1 >= Length THEN -1 ELSE since + 1
        again == heard /\ ~stands /\ answered # "right"
        anew == ~Further /\ Known /\ answered = "no way" /\ beat = -1
        after == IF hole \/ again \/ anew THEN "to ask" ELSE answered
        behind == /\ Further /\ Known /\ after = "no way"
                  /\ rest + 1 >= Apart[Least(past + 1, Times)]
        asks == in /\ (behind \/ (after = "to ask" /\ (beat = -1 \/ beat \in Marks)))
        all == Append(IF back THEN <<>> ELSE made, asks)
        state2 == IF asks THEN "waiting" ELSE after
    IN /\ joinLost => said /\ way # "down" /\ lost < Losses
       /\ answerLost => comes /\ lost + One(joinLost) < Losses
       /\ hole => heard /\ holes < Holes
       /\ link' = (way \in {"up", "rises"})
       /\ cuts' = cuts + One(way = "falls")
       /\ lost' = lost + One(joinLost) + One(answerLost)
       /\ holes' = holes + One(hole)
       /\ next' = IF said THEN JoinEvery - 1 ELSE next - 1
       /\ quiet' = silent
       /\ stands' = in
       /\ state' = state2
       /\ since' = IF asks /\ after = "to ask" /\ beat = -1 THEN 0 ELSE beat
       /\ past' = IF after # "no way" THEN 0 ELSE IF asks THEN Least(past + 1, Times) ELSE past
       /\ rest' = IF ~Known \/ asks \/ state2 = "right" THEN 0 ELSE Least(rest + 1, Longest)
       /\ run' = CASE ~Known \/ state2 = "right" -> 0
                   [] back \/ hole \/ again -> One(asks)
                   [] OTHER -> Least(run + One(asks), Cardinality(Marks) + Times)
       /\ deaf' = (asks /\ way \notin {"up", "rises"})
       /\ made' = IF Len(all) > Lease THEN Tail(all) ELSE all
       /\ clear' = IF way = "up" /\ ~joinLost /\ ~answerLost /\ ~hole
                   THEN (IF clear > Bound THEN clear ELSE clear + 1)
                   ELSE 0

Next == \E way \in Ways : \E joinLost, answerLost, hole \in BOOLEAN :
            Tick(way, joinLost, answerLost, hole)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* A member that answers is never given up for the asks one cut swallowed.
NoneSwallowed == Answers => state # "no way"

\* Once nothing is lost any more, the copy is right within the bound.
InTime == Answers /\ clear > Bound => state = "right"

\* No lease holds more asks than a beat has, but for those after a whole answer.
FewAsks == Cardinality({i \in DOMAIN made : made[i]}) <= Cardinality(Marks)

\* Each ask behind those of a beat comes as far from the one before it as its time says, where nothing
\* was learned of the member since.
Thins == [][LET nth == run' - Cardinality(Marks)
            IN nth > 0 /\ made'[Len(made')] => rest + 1 >= Apart[nth]]_vars

=============================================================================
