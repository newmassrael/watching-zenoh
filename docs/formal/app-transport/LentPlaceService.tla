---- MODULE LentPlaceService ----
(***************************************************************************)
(* What a program whose stack receives into the session's own place may    *)
(* rely on of one stream link, with no mechanism (SCE ADR 0115, D1): the   *)
(* section "RECEIVING INTO THE SESSION'S PLACE" of                         *)
(* crates/wz-capi-core/include/zext/transport.h.                           *)
(*                                                                         *)
(* One place of the link is lent at a time, and a loan ends by its commit  *)
(* alone: not by the link's end, nor by the session's letting it go. The   *)
(* bytes committed on a link that is up are read in the order they came;   *)
(* those of a link that ended are not taken. While a loan is out the       *)
(* memory of the place stands and the program's drop is not run; the       *)
(* memory is given back before the drop.                                   *)
(*                                                                         *)
(* A program told that no place is free is owed one drained: at the latest *)
(* once the session read every byte committed. A link let go owes none.    *)
(*                                                                         *)
(* Bytes are counted: the program's bytes are numbered 1, 2, ... in the    *)
(* order it commits them, and seen is the number of the last one read.     *)
(***************************************************************************)
EXTENDS Naturals

CONSTANT MaxIn      \* the most bytes the program commits

VARIABLES loan,     \* a place is lent
          up,       \* the link takes bytes
          let,      \* the session let the link go
          given,    \* the bytes committed and taken
          read,     \* the bytes read
          seen,     \* the number of the last byte read
          waits,    \* the program was told no place is free, and no drained since
          owed,     \* a drained is owed
          stands,   \* the memory the places lie in stands
          dropped   \* the program's drop was run

vars == <<loan, up, let, given, read, seen, waits, owed, stands, dropped>>

Init == /\ loan = FALSE /\ up = TRUE /\ let = FALSE
        /\ given = 0 /\ read = 0 /\ seen = 0
        /\ waits = FALSE /\ owed = FALSE /\ stands = TRUE /\ dropped = FALSE

\* A place is lent, or the program is told none is free, which a link holding no unread byte
\* never says.
Lend ==
    /\ up /\ ~loan
    /\ \/ loan' = TRUE /\ UNCHANGED waits
       \/ given > read /\ waits' = TRUE /\ UNCHANGED loan
    /\ UNCHANGED <<up, let, given, read, seen, owed, stands, dropped>>

\* A commit whose bytes are taken: the next place is lent, or the program is told none is free.
CommitTaken ==
    /\ loan /\ up
    /\ \E n \in 1..(MaxIn - given) : given' = given + n
    /\ \/ UNCHANGED <<loan, waits>>
       \/ loan' = FALSE /\ waits' = TRUE
    /\ UNCHANGED <<up, let, read, seen, owed, stands, dropped>>

\* A commit that takes nothing: of no bytes, on a link that ended, or of more than was lent, which
\* ends the link. No drained follows it.
CommitNothing ==
    /\ loan /\ loan' = FALSE
    /\ up' \in {up, FALSE}
    /\ UNCHANGED <<let, given, read, seen, waits, owed, stands, dropped>>

Read ==
    /\ \E n \in 1..(given - read) : read' = read + n
    /\ seen' = read'
    /\ owed' \in {owed, TRUE}
    /\ (waits /\ ~let /\ read' = given) => owed'
    /\ UNCHANGED <<loan, up, let, given, waits, stands, dropped>>

Drained ==
    /\ owed /\ ~let
    /\ owed' = FALSE /\ waits' = FALSE
    /\ UNCHANGED <<loan, up, let, given, read, seen, stands, dropped>>

\* The program tells the link's end.
End ==
    /\ up /\ up' = FALSE
    /\ UNCHANGED <<loan, let, given, read, seen, waits, owed, stands, dropped>>

LetGo ==
    /\ ~let /\ let' = TRUE /\ up' = FALSE /\ owed' = FALSE
    /\ UNCHANGED <<loan, given, read, seen, waits, stands, dropped>>

\* The memory is given back, the program's drop is run, or the one and then the other.
Finish ==
    /\ let /\ ~loan
    /\ stands' \in {stands, FALSE} /\ dropped' \in {dropped, TRUE}
    /\ dropped' => ~stands'
    /\ UNCHANGED <<loan, up, let, given, read, seen, waits, owed>>

Next == Lend \/ CommitTaken \/ CommitNothing \/ Read \/ Drained \/ End \/ LetGo \/ Finish

Spec == Init /\ [][Next]_vars
====
