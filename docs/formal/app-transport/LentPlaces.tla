---- MODULE LentPlaces ----
(***************************************************************************)
(* How the table of a transport's links lends a stream's receive           *)
(* (LentPlaceService): one link, from when it is up.                       *)
(*                                                                         *)
(* What each step is of, in crates/wz-session-core/src:                    *)
(*   the ring, the run lent of it and what is held: RxRing                 *)
(*     (app_link_table.rs: behind, lend, end_loan, start_over, oldest,     *)
(*     consume);                                                           *)
(*   the refusal and the drained owed for it: Link::lend_next and          *)
(*     Link::note_read (app_link_table.rs);                                *)
(*   a commit: AppLinkTable::commit_place, then what its host does out of  *)
(*     the table's lock (app_transport.rs, AppTransport::commit_place) and *)
(*     the hold it lets go of last (crates/wz-capi-pico/src/               *)
(*     receive_place.rs);                                                  *)
(*   the row freed: Link::is_done, AppLinkTable::free_if_done.             *)
(* Each step but the tail of a commit is one hold of the table's lock.     *)
(*                                                                         *)
(* The program's stack writes its place at any time while it is lent, and  *)
(* the program may ask for a place, commit, tell the link's end and let go *)
(* of its own reference in any order, on any thread. A second ask while a  *)
(* loan is out is refused and changes nothing, so it is a step only with   *)
(* OneLoan out. A place is a run of the ring. A read may end past the      *)
(* bytes that were there when it began, which the code's does not.         *)
(*                                                                         *)
(* The code's least run is a quarter of what the link may hold. Least      *)
(* stands for it: with two of five bytes a rest is passed over, and a ring *)
(* half read has a run.                                                    *)
(*                                                                         *)
(* Not modelled: the calls of the session's beside the close and drained   *)
(* (AppTransport), the mark that wakes the reader, a commit that names     *)
(* another link, and a program that calls zext_transport_received between  *)
(* loans.                                                                  *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS Slots,          \* the loans the program may try to hold at once, positive numbers
          Room,           \* the bytes of the ring's storage
          Least,          \* the least bytes a place is lent of
          MaxIn,          \* the most bytes the program commits
          SettleAtOnce,   \* that no place is free and that drained is owed are one step
          OneLoan,        \* no place is lent while one is
          KeepLentRow,    \* no row is freed with a place of it lent
          KeepReadRow,    \* no row is freed while the session reads a place of it
          CloseKeepsLoan, \* the session's letting go of a link ends no loan of it
          RestPassedOver, \* the reader goes on at the front where a loan passed the rest over
          LeastFits,      \* a place is lent wherever that many bytes lie free in one run
          HoldTransport,  \* a loan holds a reference of the transport
          RefLast         \* a commit lets go of that reference after all else it does

ASSUME /\ Slots \subseteq Nat \ {0} /\ Room \in Nat \ {0} /\ MaxIn \in Nat
       /\ Least \in 1..Room

VARIABLES ring,      \* the table's: where the oldest unread byte is, how many are unread, where the
                     \* storage goes on at its front, whether they are being read, the loan's name
                     \* or 0
          cell,      \* the number of the byte in each cell of the storage
          slot,      \* the program's side of each loan, and where the commit that ended it is
          life,      \* up, gone (the program ended it), closing, closed
          released,  \* the session let the link go
          refused,   \* Link::refused_full
          drainDue,  \* Link::drained_due
          drainOut,  \* the program's drained is out
          waits,     \* the program was told no place is free, and no drained since
          given, read, seen,
          freed,     \* the row is free
          retired,   \* the count of the session's memory its rows held was given back
          sess,      \* the session stands: a count of its memory and a reference of the transport
          prog,      \* the program's own reference of the transport
          dropped    \* the program's drop was run

table == <<ring, cell, life, released, refused, drainDue, drainOut, freed, retired>>
counts == <<waits, given, read, seen>>
refs == <<sess, prog, dropped>>
vars == <<ring, cell, slot, life, released, refused, drainDue, drainOut, waits, given, read, seen,
          freed, retired, sess, prog, dropped>>

NoSlot == [st |-> "none", at |-> 0, len |-> 0, w |-> 0]

Init ==
    /\ ring = [head |-> 0, len |-> 0, end |-> Room, being |-> FALSE, loan |-> 0]
    /\ cell = [k \in 1..Room |-> 0]
    /\ slot = [i \in Slots |-> NoSlot]
    /\ life = "up" /\ released = FALSE
    /\ refused = FALSE /\ drainDue = FALSE /\ drainOut = FALSE /\ waits = FALSE
    /\ given = 0 /\ read = 0 /\ seen = 0
    /\ freed = FALSE /\ retired = FALSE
    /\ sess = TRUE /\ prog = TRUE /\ dropped = FALSE

-----------------------------------------------------------------------------
\* The ring
Min(a, b) == IF a < b THEN a ELSE b

FreeBytes(q) == q.end - q.len

\* Where the next byte held lands.
Behind(q) == LET at == q.head + q.len IN IF at >= q.end THEN at - q.end ELSE at

StartOver(q) == IF q.len = 0 /\ q.loan = 0 THEN [q EXCEPT !.head = 0, !.end = Room] ELSE q

LeastRun == IF LeastFits THEN Least ELSE Least + 1

\* Where the next loan would lie, and where the storage goes on at its front then: behind what is
\* held, or from the front with the rest passed over. A length of 0 says nowhere.
NextRun(q) ==
    LET at == Behind(q)
        run == Min(FreeBytes(q), q.end - at)
        front == FreeBytes(q) - run
    IN IF run >= LeastRun THEN [at |-> at, len |-> run, end |-> q.end]
       ELSE IF front >= LeastRun THEN [at |-> 0, len |-> front, end |-> at]
       ELSE [at |-> 0, len |-> 0, end |-> q.end]

HasRun(q) == q.loan # 0 \/ NextRun(q).len # 0

ReadDown(q) == 2 * q.len <= Room

LentTo(n) == [st |-> "out", at |-> n.at, len |-> n.len, w |-> 0]
Lent(q, i, n) == [q EXCEPT !.end = n.end, !.loan = i]

\* Where the reader goes on at the front, and the oldest bytes that lie in one run before it.
ReadLap(q) == IF RestPassedOver THEN q.end ELSE Room
Oldest(q) == Min(q.len, ReadLap(q) - q.head)

\* The row may be freed.
Done(q, lf, rel, due, out) ==
    /\ rel /\ lf = "closed" /\ ~due /\ ~out
    /\ KeepLentRow => q.loan = 0
    /\ KeepReadRow => ~q.being

\* A step of the session's or the host's that may free the row gives back what the row kept.
Free(q, lf, rel, due, out) ==
    /\ freed' = (freed \/ Done(q, lf, rel, due, out))
    /\ retired' = (retired \/ Done(q, lf, rel, due, out))

\* The transport's references: the last let go of runs the program's drop.
Holding == {"out", "refusing", "retire", "ref", "early"}
NoRef(se, pr, sl) ==
    ~se /\ ~pr /\ (HoldTransport => \A i \in Slots : sl[i].st \notin Holding)

-----------------------------------------------------------------------------
\* The program and its stack

\* The program is told none is free. With SettleAtOnce out, what the table owes for it is written
\* under another hold of the lock.
TellNone(i, after) ==
    IF SettleAtOnce
    THEN /\ refused' = TRUE /\ waits' = TRUE
         /\ slot' = [slot EXCEPT ![i] = [NoSlot EXCEPT !.st = after]]
    ELSE /\ slot' = [slot EXCEPT ![i] = [NoSlot EXCEPT !.st = "refusing"]]
         /\ UNCHANGED <<refused, waits>>

Ask(i) ==
    /\ slot[i].st = "none" /\ prog /\ life = "up"
    /\ OneLoan => ring.loan = 0
    /\ LET n == NextRun(ring) IN
       IF n.len # 0
       THEN /\ ring' = Lent(ring, i, n)
            /\ slot' = [slot EXCEPT ![i] = LentTo(n)]
            /\ UNCHANGED <<refused, waits>>
       ELSE /\ TellNone(i, "none")
            /\ UNCHANGED ring
    /\ UNCHANGED <<cell, life, released, drainDue, drainOut, given, read, seen, freed, retired,
                   refs>>

Refuse(i) ==
    /\ slot[i].st = "refusing"
    /\ slot' = [slot EXCEPT ![i].st = "ref"]
    /\ IF life = "up" THEN refused' = TRUE /\ waits' = TRUE ELSE UNCHANGED <<refused, waits>>
    /\ UNCHANGED <<ring, cell, life, released, drainDue, drainOut, given, read, seen, freed,
                   retired, refs>>

\* The stack writes the next byte of the place lent to it, whatever became of the link.
StackWrites(i) ==
    /\ slot[i].st = "out" /\ slot[i].w < slot[i].len /\ given + slot[i].w < MaxIn
    /\ cell' = [cell EXCEPT ![slot[i].at + slot[i].w + 1] = given + slot[i].w + 1]
    /\ slot' = [slot EXCEPT ![i].w = @ + 1]
    /\ UNCHANGED <<ring, life, released, refused, drainDue, drainOut, counts, freed, retired, refs>>

\* The program commits what its stack wrote, or nothing. A loan the table does not know is over.
Commit(i, n) ==
    /\ slot[i].st = "out" /\ n \in {0, slot[i].w}
    /\ IF ring.loan # i
       THEN /\ slot' = [slot EXCEPT ![i] = [NoSlot EXCEPT !.st = "ref"]]
            /\ UNCHANGED <<ring, refused, waits, given, freed>>
       ELSE LET takes == n # 0 /\ life = "up"
                q == StartOver([ring EXCEPT !.loan = 0, !.len = @ + (IF takes THEN n ELSE 0)])
                nx == NextRun(q)
                done == Done(q, life, released, drainDue, drainOut) /\ ~freed
            IN IF takes
               THEN /\ given' = given + n
                    /\ UNCHANGED freed
                    /\ IF nx.len # 0
                       THEN /\ ring' = Lent(q, i, nx)
                            /\ slot' = [slot EXCEPT ![i] = LentTo(nx)]
                            /\ UNCHANGED <<refused, waits>>
                       ELSE ring' = q /\ TellNone(i, "ref")
               ELSE /\ ring' = q
                    /\ freed' = (freed \/ done)
                    /\ slot' = [slot EXCEPT ![i] = [NoSlot EXCEPT !.st =
                                    IF ~done THEN "ref" ELSE IF RefLast THEN "retire"
                                    ELSE "early"]]
                    /\ UNCHANGED <<refused, waits, given>>
    /\ UNCHANGED <<cell, life, released, drainDue, drainOut, read, seen, retired, refs>>

\* The program commits more than it was lent: the link fails.
Overrun(i) ==
    /\ slot[i].st = "out" /\ ring.loan = i /\ life = "up"
    /\ ring' = StartOver([ring EXCEPT !.loan = 0])
    /\ life' = "gone"
    /\ slot' = [slot EXCEPT ![i] = [NoSlot EXCEPT !.st = "ref"]]
    /\ UNCHANGED <<cell, released, refused, drainDue, drainOut, counts, freed, retired, refs>>

\* The commit that freed the row gives back, out of the table's lock and through the transport,
\* the memory the row kept.
Retire(i) ==
    /\ slot[i].st \in {"retire", "late"}
    /\ retired' = TRUE
    /\ slot' = [slot EXCEPT ![i].st = IF @ = "retire" THEN "ref" ELSE "none"]
    /\ UNCHANGED <<ring, cell, life, released, refused, drainDue, drainOut, counts, freed, refs>>

\* The commit that handed back no place lets go of the place's reference.
LetRef(i) ==
    /\ slot[i].st \in {"ref", "early"}
    /\ slot' = [slot EXCEPT ![i].st = IF @ = "ref" THEN "none" ELSE "late"]
    /\ dropped' = (dropped \/ NoRef(sess, prog, slot'))
    /\ UNCHANGED <<table, counts, sess, prog>>

ProgramEnds ==
    /\ life = "up" /\ life' = "gone"
    /\ UNCHANGED <<ring, cell, slot, released, refused, drainDue, drainOut, counts, freed, retired,
                   refs>>

ProgramLetsGo ==
    /\ prog /\ prog' = FALSE
    /\ dropped' = (dropped \/ NoRef(sess, FALSE, slot))
    /\ UNCHANGED <<table, slot, counts, sess>>

-----------------------------------------------------------------------------
\* The session and its host

\* The session starts to read the oldest unread bytes where they lie.
Hold ==
    /\ ~ring.being /\ ~released /\ Oldest(ring) # 0
    /\ ring' = [ring EXCEPT !.being = TRUE]
    /\ UNCHANGED <<cell, slot, life, released, refused, drainDue, drainOut, counts, freed,
                   retired, refs>>

\* It read n of them and reads there no more; none only where the link was let go meanwhile.
ReadEnds(n) ==
    /\ ring.being /\ n <= Oldest(ring) /\ (n = 0 => released)
    /\ LET h == ring.head + n
           lap == ReadLap(ring)
           q == StartOver([ring EXCEPT !.being = FALSE, !.len = @ - n,
                                     !.head = IF h >= lap THEN h - lap ELSE h,
                                     !.end = IF h >= lap THEN Room ELSE @])
           down == refused /\ ReadDown(q)
       IN /\ ring' = q
          /\ read' = read + n
          /\ seen' = IF n = 0 THEN seen
                     ELSE IF \A k \in 1..n : cell[ring.head + k] = read + k THEN read + n ELSE 0
          /\ refused' = (refused /\ ~down)
          /\ drainDue' = (drainDue \/ down)
          /\ Free(q, life, released, drainDue \/ down, drainOut)
    /\ UNCHANGED <<cell, slot, life, released, drainOut, waits, given, refs>>

DrainedBegins ==
    /\ drainDue /\ ~drainOut
    /\ drainDue' = FALSE /\ drainOut' = TRUE /\ waits' = FALSE
    /\ UNCHANGED <<ring, cell, slot, life, released, refused, given, read, seen, freed, retired,
                   refs>>

DrainedReturns ==
    /\ drainOut /\ drainOut' = FALSE
    /\ Free(ring, life, released, drainDue, FALSE)
    /\ UNCHANGED <<ring, cell, slot, life, released, refused, drainDue, counts, refs>>

\* The session lets the link go. Without CloseKeepsLoan the table forgets the loan with it.
Release ==
    /\ ~released /\ released' = TRUE
    /\ life' = IF life = "up" THEN "closing" ELSE "closed"
    /\ refused' = FALSE /\ drainDue' = FALSE
    /\ LET q == IF CloseKeepsLoan THEN ring ELSE StartOver([ring EXCEPT !.loan = 0])
       IN ring' = q /\ Free(q, life', TRUE, FALSE, drainOut)
    /\ UNCHANGED <<cell, slot, drainOut, counts, refs>>

CloseReturns ==
    /\ life = "closing" /\ life' = "closed"
    /\ Free(ring, "closed", released, drainDue, drainOut)
    /\ UNCHANGED <<ring, cell, slot, released, refused, drainDue, drainOut, counts, refs>>

\* The session is dropped: its count of its memory and its reference of the transport go.
SessionDropped ==
    /\ sess /\ released /\ life = "closed" /\ ~ring.being /\ ~drainOut
    /\ sess' = FALSE
    /\ dropped' = (dropped \/ NoRef(FALSE, prog, slot))
    /\ UNCHANGED <<table, slot, counts, prog>>

-----------------------------------------------------------------------------
Next ==
    \/ \E i \in Slots : \/ Ask(i) \/ Refuse(i) \/ StackWrites(i) \/ Overrun(i)
                        \/ Retire(i) \/ LetRef(i)
                        \/ \E n \in 0..Room : Commit(i, n)
    \/ ProgramEnds \/ ProgramLetsGo
    \/ Hold \/ (\E n \in 0..Room : ReadEnds(n))
    \/ DrainedBegins \/ DrainedReturns \/ Release \/ CloseReturns \/ SessionDropped

Spec == Init /\ [][Next]_vars

\* The session, its host and the calls they make end; the program owes no commit.
Fairness ==
    /\ WF_vars(Hold) /\ WF_vars(\E n \in 0..Room : ReadEnds(n))
    /\ WF_vars(DrainedBegins) /\ WF_vars(DrainedReturns) /\ WF_vars(CloseReturns)
    /\ \A i \in Slots : WF_vars(Refuse(i))

LiveSpec == Spec /\ Fairness

\* A program told none is free is told drained, or its link is let go.
DrainedTold == (waits /\ ~released) ~> (~waits \/ released)

\* A link let go is forgotten once no place of it is lent.
Forgotten == (released /\ \A i \in Slots : slot[i].st # "out") ~> freed

-----------------------------------------------------------------------------
Out(i) == slot[i].st = "out"
MemoryStands == sess \/ ~retired

\* No stream is read down to half with the program told no place is free and no drained owed for it.
RefusalOwed == (waits /\ life = "up" /\ ReadDown(ring)) => drainDue

\* A stream read down to half has a place to lend, so the ask of a program told drained finds one
\* where it received nothing since.
ReadDownHasRun == ReadDown(ring) => HasRun(ring)

OneLoanOut == \A i, j \in Slots : (Out(i) /\ Out(j)) => i = j

\* A loan the program did not commit is one the table knows.
LoanIsTheTables == \A i \in Slots : Out(i) => ring.loan = i

\* What the stack writes into is a row's that is not free, in memory not given back.
LentStands == \A i \in Slots : Out(i) => ~freed /\ MemoryStands

ReadRowHeld == ring.being => ~freed

ReadInOrder == seen = read

DropAfterLoans == dropped => \A i \in Slots : ~Out(i)

\* A commit reaches the transport for nothing after the program's drop.
NothingAfterDrop == dropped => \A i \in Slots : slot[i].st \notin {"refusing", "retire", "late"}

-----------------------------------------------------------------------------
Service == INSTANCE LentPlaceService WITH
    loan <- \E i \in Slots : Out(i),
    up <- life = "up",
    let <- released,
    owed <- drainDue,
    stands <- MemoryStands

Refines == Service!Spec
====
