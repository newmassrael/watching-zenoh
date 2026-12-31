---------------------------- MODULE GroupAskAlike ----------------------------
(***************************************************************************)
(* What an ask of a group costs the nodes of zenoh-pico in it (level 2 of  *)
(* SCE ADR 0115, D2). A design: no build holds it whole yet.               *)
(*                                                                         *)
(* A node of zenoh-pico keeps the tokens of the others by their number     *)
(* alone, whoever said them, and each session of it numbers its own from   *)
(* one. So two of them say their first tokens under the same number, and a *)
(* third that holds the one and hears the other opens its transport again  *)
(* and tells its program every token it held gone, though the nodes stand. *)
(* That comes of what the two declare. But an ask is heard by the whole    *)
(* group and has both say their tokens again, so each ask of this session  *)
(* may do it once more.                                                    *)
(*                                                                         *)
(* An ask is therefore made where a word may be missing, and at no token   *)
(* that was heard (OnlyMissing): the tokens told gone by it are then no    *)
(* more than the datagrams that were lost (PaidByLoss). What is missing is *)
(* asked for all the same, and comes back (Returns).                       *)
(*                                                                         *)
(* Each constant that is a part of the protocol can be switched off, and   *)
(* TLC must then find a violation.                                         *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   The three nodes of zenoh-pico and the asker have met, and nothing was *)
(*     missing then. A node met later is asked, and that costs what it     *)
(*     does here.                                                          *)
(*   The third node hears all that is said: what it does of a loss is its  *)
(*     own. Its transport is open again before the next word.              *)
(*   An ask and its answers are one step; what is lost of them is lost     *)
(*     there.                                                              *)
(***************************************************************************)
EXTENDS Integers

CONSTANTS
    Losses,       \* the datagrams that may be lost (bounds the exploration)

    OnlyMissing,  \* no ask is made at a token that was heard
    AskBack       \* one is where a word is missing

VARIABLES
    fresh,        \* the nodes that have not declared their token yet
    up,           \* those that did
    known,        \* those that said a token in an answer to an ask
    told,         \* the nodes whose token the asker's program is told alive
    gap,          \* a word of the group is missing to the asker
    due,          \* the asker is to ask
    held,         \* whose token the third node holds under the number, or none
    gone,         \* the tokens that stand which an ask had it tell gone
    lost          \* what is used up of the bound

vars == <<fresh, up, known, told, gap, due, held, gone, lost>>

\* Two nodes of zenoh-pico that declare a token each, under the one number.
Nodes == {1, 2}
None == 0

Init == /\ fresh = Nodes
        /\ up = {}
        /\ known = {}
        /\ told = {}
        /\ gap = FALSE
        /\ due = FALSE
        /\ held = None
        /\ gone = 0
        /\ lost = 0

-----------------------------------------------------------------------------
\* What the third node holds once it heard the token of n.
Hears(h, n) == IF h \in {None, n} THEN n ELSE None

Declare(n) ==
    /\ n \in fresh
    /\ fresh' = fresh \ {n}
    /\ up' = up \cup {n}
    /\ held' = Hears(held, n)
    /\ \/ /\ told' = told \cup {n}
          /\ due' = (due \/ (~OnlyMissing /\ n \notin known))
          /\ UNCHANGED <<gap, lost>>
       \/ /\ lost < Losses
          /\ lost' = lost + 1
          /\ gap' = TRUE
          /\ UNCHANGED <<told, due>>
    /\ UNCHANGED <<known, gone>>

\* The next JOIN of the node says that a number of it is missing.
Reveal ==
    /\ gap
    /\ gap' = FALSE
    /\ due' = (due \/ AskBack)
    /\ UNCHANGED <<fresh, up, known, told, held, gone, lost>>

\* first and second say what they hold, one after the other. The third node tells a token gone for
\* each word of them that is of another node's than the one it holds.
Answered(first, second) ==
    LET once == IF first \in up THEN Hears(held, first) ELSE held
        twice == IF second \in up THEN Hears(once, second) ELSE once
        drops == (IF held # None /\ once = None THEN 1 ELSE 0)
                   + (IF once # None /\ twice = None THEN 1 ELSE 0)
    IN /\ held' = twice
       /\ gone' = gone + drops

Ask ==
    /\ due
    /\ \E first \in Nodes : \E second \in Nodes \ {first} : Answered(first, second)
    /\ \/ /\ due' = FALSE
          /\ told' = up
          /\ known' = known \cup up
          /\ UNCHANGED lost
       \/ /\ lost < Losses
          /\ lost' = lost + 1
          /\ UNCHANGED <<due, told, known>>
    /\ UNCHANGED <<fresh, up, gap>>

-----------------------------------------------------------------------------
Next == (\E n \in Nodes : Declare(n)) \/ Reveal \/ Ask

Spec == Init /\ [][Next]_vars

\* The nodes go on saying their JOINs, and the asker asks what it is to ask.
LiveSpec == Spec /\ WF_vars(Reveal) /\ WF_vars(Ask)

-----------------------------------------------------------------------------
\* Of the tokens that stand, no more are told gone by the asks than datagrams were lost.
PaidByLoss == gone <= lost

\* And each that stands is told alive to the asker's program in the end.
Returns == <>[](up \subseteq told)

=============================================================================
