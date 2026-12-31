---------------------------- MODULE GroupAskHarm ----------------------------
(***************************************************************************)
(* How a node of a group asks for the tokens of the others without         *)
(* silencing any (level 2 of SCE ADR 0115, D2). A design: no build holds   *)
(* it whole yet.                                                           *)
(*                                                                         *)
(* A node that shares a list of key numbers takes an ask for tokens that   *)
(* spells its key, or that names it by a number of the list, for one it    *)
(* cannot answer, and says nothing more to anyone while it goes on         *)
(* standing. An ask that names its key by a number the asker declares in   *)
(* the same datagram, and that no list holds, it takes well. Every node of *)
(* the group hears an ask, one the asker has not met among them, so what   *)
(* an ask may do is of its form alone, and no knowledge of the members met *)
(* can choose a harmful one safely (Numbered).                             *)
(*                                                                         *)
(* A node of zenoh-pico writes down the number of each such ask, once more *)
(* for each, and strikes it out only when the asker takes it back. So the  *)
(* datagram takes it back behind the ask, which is answered by then        *)
(* (Undeclared): a get may be made without end.                            *)
(*                                                                         *)
(* The three nodes beside the asker:                                       *)
(*   pico    one of zenoh-pico, whose tokens are to be known. It answers   *)
(*           each ask with those it declares and a Final                   *)
(*   list    one that shares a list, and answers with a Final alone        *)
(*   mute    another that does, and answers nothing                        *)
(* Each is there all along, and met as its first JOIN is heard.            *)
(*                                                                         *)
(* Two things are to hold together (ReturnsHarmlessly): no node is         *)
(* silenced by an ask of this session, and each token of the pico node     *)
(* that was lost comes back. An ask ends by time, for each member alone,   *)
(* since one of them says nothing to it (OwnTime).                         *)
(*                                                                         *)
(* Each constant that is a part of the protocol can be switched off, and   *)
(* TLC must then find a violation.                                         *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   What each of the three does with an ask is as measured. A node once   *)
(*     silenced stays so.                                                  *)
(*   An ask, its answer and the window for it are one step; what is lost   *)
(*     of them is lost there. How the copy of one member stays right in    *)
(*     every order of the two is GroupMemberKnowledge's.                   *)
(*   Fewer asks are lost one after another than a beat has.                *)
(***************************************************************************)
EXTENDS Integers

CONSTANTS
    Tokens,       \* the tokens the pico node may declare
    Beat,         \* the asks of one beat
    Losses,       \* the datagrams that may be lost (bounds the exploration)
    Cuts,         \* the times the link is cut (bounds it)
    Gets,         \* the liveliness gets of the program (bounds it)

    Numbered,     \* the asker's own asks name their key by a number declared beside them
    KeyOutside,   \* no list of a node of the group holds that number
    GetNumbered,  \* the ask of a program's get does so too
    Undeclared,   \* the datagram of an ask takes the number back behind it
    NoReplay,     \* a subscription says its ask no second time as the link is back
    AskBack,      \* a hole, and the link come back, are asked for
    OwnTime       \* the ask of one member ends by time, whatever the others said

VARIABLES
    met,       \* the nodes the asker has met
    due,       \* those of them it is to ask
    used,      \* the asks each of them was given in its beat
    link,      \* the group carries datagrams
    fresh,     \* the tokens the pico node has not declared yet
    up,        \* those it declares
    told,      \* those the program is told alive
    gap,       \* one of its declarations was not heard
    silenced,  \* the nodes an ask of this session silenced
    written,   \* the pico node holds a number of an ask that is over
    lost, cuts, gets  \* what is used up of the bounds

vars == <<met, due, used, link, fresh, up, told, gap, silenced, written, lost, cuts,
          gets>>

Listed == {"list", "mute"}
Nodes == {"pico"} \cup Listed

Init == /\ met = {}
        /\ due = {}
        /\ used = [n \in Nodes |-> 0]
        /\ link = TRUE
        /\ fresh = Tokens
        /\ up = {}
        /\ told = {}
        /\ gap = FALSE
        /\ silenced = {}
        /\ written = FALSE
        /\ lost = 0
        /\ cuts = 0
        /\ gets = 0

-----------------------------------------------------------------------------
Declare(t) ==
    /\ t \in fresh
    /\ fresh' = fresh \ {t}
    /\ up' = up \cup {t}
    /\ \/ /\ link
          /\ told' = IF "pico" \in met THEN told \cup {t} ELSE told
          /\ UNCHANGED <<gap, lost>>
       \/ /\ link /\ lost < Losses
          /\ lost' = lost + 1
          /\ gap' = TRUE
          /\ UNCHANGED told
       \/ /\ ~link
          /\ gap' = TRUE
          /\ UNCHANGED <<told, lost>>
    /\ UNCHANGED <<met, due, used, link, silenced, written, cuts, gets>>

\* The first JOIN of a node that still speaks is heard.
Meet(n) ==
    /\ link /\ n \notin met /\ n \notin silenced
    /\ met' = met \cup {n}
    /\ due' = due \cup {n}
    /\ gap' = (gap /\ n # "pico")
    /\ UNCHANGED <<used, link, fresh, up, told, silenced, written, lost, cuts, gets>>

\* A JOIN of the pico node says that a number of it is missing.
Reveal ==
    /\ link /\ gap /\ "pico" \in met
    /\ gap' = FALSE
    /\ due' = IF AskBack THEN due \cup {"pico"} ELSE due
    /\ UNCHANGED <<met, used, link, fresh, up, told, silenced, written, lost, cuts, gets>>

\* The ask goes to the group: heard are the nodes it comes to, and back says whether the pico
\* node's answer comes to the asker.
AskThem(heard, back) ==
    LET hurt == IF Numbered /\ KeyOutside THEN {} ELSE heard \cap Listed
        said == (IF "pico" \in heard /\ back THEN {"pico"} ELSE {})
                  \cup ((heard \cap {"list"}) \ (silenced \cup hurt))
        open == due \ said
        next == [n \in Nodes |-> IF n \in open THEN used[n] + 1 ELSE 0]
        over == {n \in open : next[n] >= Beat}
    IN /\ silenced' = silenced \cup hurt
       /\ written' = (written \/ (Numbered /\ ~Undeclared /\ "pico" \in heard))
       /\ told' = IF "pico" \in heard /\ back /\ "pico" \in met THEN up ELSE told
       /\ due' = IF OwnTime THEN open \ over ELSE open
       /\ used' = [n \in Nodes |-> IF n \in over THEN 0 ELSE next[n]]

\* Without a number declared beside it, the ask spells its key where no member met is known to
\* share a list, and is not made where one is.
Ask ==
    /\ link /\ due # {}
    /\ IF Numbered \/ met \cap Listed = {}
       THEN \/ /\ AskThem(Nodes, TRUE)
               /\ UNCHANGED lost
            \/ /\ lost < Losses
               /\ lost' = lost + 1
               /\ \/ \E n \in Nodes : AskThem(Nodes \ {n}, n # "pico")
                  \/ AskThem(Nodes, FALSE)
       ELSE /\ due' = {}
            /\ used' = [n \in Nodes |-> 0]
            /\ UNCHANGED <<told, silenced, written, lost>>
    /\ UNCHANGED <<met, link, fresh, up, gap, cuts, gets>>

Cut ==
    /\ link /\ cuts < Cuts
    /\ cuts' = cuts + 1
    /\ link' = FALSE
    /\ UNCHANGED <<met, due, used, fresh, up, told, gap, silenced, written, lost, gets>>

Rejoin ==
    /\ ~link
    /\ link' = TRUE
    /\ due' = IF AskBack THEN due \cup met ELSE due
    /\ silenced' = IF NoReplay THEN silenced ELSE silenced \cup Listed
    /\ UNCHANGED <<met, used, fresh, up, told, gap, written, lost, cuts, gets>>

Get ==
    /\ link /\ gets < Gets
    /\ gets' = gets + 1
    /\ told' = IF "pico" \in met THEN up ELSE told
    /\ silenced' = IF GetNumbered /\ KeyOutside THEN silenced ELSE silenced \cup Listed
    /\ written' = (written \/ (GetNumbered /\ ~Undeclared))
    /\ UNCHANGED <<met, due, used, link, fresh, up, gap, lost, cuts>>

-----------------------------------------------------------------------------
Next == \/ \E t \in Tokens : Declare(t)
        \/ \E n \in Nodes : Meet(n)
        \/ Reveal \/ Ask \/ Cut \/ Rejoin \/ Get

Spec == Init /\ [][Next]_vars

\* The nodes go on saying their JOINs, the asker asks what it is to ask, and the link comes back.
LiveSpec == /\ Spec
            /\ \A n \in Nodes : WF_vars(Meet(n))
            /\ WF_vars(Reveal) /\ WF_vars(Ask) /\ WF_vars(Rejoin)

-----------------------------------------------------------------------------
\* No ask of this session silences a node, met or not.
Harmless == silenced = {}

\* An ask that is over leaves nothing in a node of zenoh-pico.
NothingKept == ~written

\* And with that, every token of the pico node that stands is told alive in the end.
ReturnsHarmlessly == []Harmless /\ <>[](up \subseteq told)

\* Nothing is asked for ever, beside a node that says nothing to an ask.
Rests == <>[](due = {})

=============================================================================
