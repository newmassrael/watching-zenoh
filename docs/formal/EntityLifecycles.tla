---------------------------- MODULE EntityLifecycles ----------------------------
(***************************************************************************)
(* How the C ABI keeps EntityLifecycleService (level 2 of SCE ADR 0115):   *)
(* the structure of docs/c-abi-architecture.md (sections 2 to 4 and 8.5)   *)
(* and of docs/c-abi-migration/sce-seam.md (section 4.6).                  *)
(*                                                                         *)
(* The engine of today (crates/wz-capi-coop/src/engine.rs) takes these     *)
(* steps by other means than the ones named below. Its door is a hold of   *)
(* the session's lock, under which a row is ended once. A row of the       *)
(* session's tables keeps the closure and the latch of its calls           *)
(* (crates/wz-session-core/src/row_callback.rs, CallLatch). An             *)
(* undeclaration made outside every callback joins that latch and lets the *)
(* row go once no call runs; one made inside a callback returns, and the   *)
(* last call lets the row go. The close ends the rows and waits for their  *)
(* calls as an undeclaration does. Not built yet, of the parts below:      *)
(* the end of a handle as an input of the sans-I/O core (ended(handle)),   *)
(* the façade's own table of closures, and the close as an ask the session *)
(* machine answers. Its parts:                                             *)
(*   THE DOOR. Every input of the session goes through one door of its     *)
(*   sans-I/O core, one at a time: a declaration and a get (an ask), an    *)
(*   end of a handle (the input ended(handle)), a close, a get's Final or  *)
(*   timeout. The core's table says whether a row is live, ended or        *)
(*   refused (row), and the door decides each end once (EndOnce): an end  *)
(*   of a row already ended changes nothing. A refused ask leaves no row  *)
(*   (RefuseClosed). Each end it takes owes the closure one drop (owed).   *)
(*   THE OUTPUTS. The core hands out a call of a row's callback only while *)
(*   the row is live (StopAtEnd); the call is pinned in the row as it is  *)
(*   handed out, and runs with no lock held, on the thread that took it.   *)
(*   THE ROW'S LATCH. The façade keeps the program's closure in a table    *)
(*   of its own under the row's handle; the calls pinned and not returned *)
(*   are the latch's count, here the frames of each thread's stack. The   *)
(*   closure is dropped once the count is none (LastRelease), by whoever  *)
(*   lets the last call go, or by the end itself when none runs.           *)
(*   THE WAIT. An undeclaration and a close are asks answered later: the  *)
(*   façade returns once the latch of each row they ended counts no call  *)
(*   and its drop has run (LatchWait); on a thread inside a callback the   *)
(*   wait is not made (InsideSkips), or, in the form InsideWaits, counts   *)
(*   the calls of other threads alone.                                     *)
(*                                                                         *)
(* No lock, function or field of an implementation is named; a lock order *)
(* that keeps these steps one at a time is the implementation's.           *)
(*                                                                         *)
(* Taken as given: what EntityLifecycleService takes (ProgramOrder in the  *)
(* form InsideWaits, the fairness of LiveSpec). Each part above is a       *)
(* constant a configuration takes out. A row's callback is called at most  *)
(* MaxCalls times: past a bound, a callback re-entered for ever on its own *)
(* thread (a put in it reaching it again, and again) never returns, which  *)
(* no fairness of a single return excludes.                                *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Threads, Decls, Gets, Plain, MaxDepth, InsideWaits, ProgramOrder,
          MaxCalls,     \* the calls of one row, for a finite exploration
          StopAtEnd,    \* the core hands out no call of an ended row
          LatchWait,    \* an end returns once its rows' latches are empty and dropped
          InsideSkips,  \* inside a callback, the wait leaves out the caller's own calls
          LastRelease,  \* a closure is dropped once no call of its row runs
          EndOnce,      \* the door takes the end of a row once
          RefuseClosed  \* the door refuses a declaration once a close has begun

VARIABLES session,  \* the core's: open, closing or closed
          row,      \* row[e]: the core's table: none, live, ended or refused
          handle,   \* handle[e]: the program's handle: none, held or moved
          stack,    \* stack[t]: the calls thread t is inside of, innermost last
          owed,     \* owed[r]: the drops of r's closure the ends taken owe
          drops,    \* drops[r]: the drops of r's closure made
          said,     \* said[t]: what the last call thread t returned from answered
          cause,    \* cause[e]: what ended e
          late,     \* history: a call after an end returned, or an end that waits returned early
          early,    \* history: a closure dropped while a call of its row ran
          returned, \* returned[r]: an end of r has returned to the program
          calls     \* calls[r]: the calls of r begun, for a finite exploration

vars == <<session, row, handle, stack, owed, drops, said, cause, late, early, returned, calls>>

Rows == Decls \cup Gets
Handled == Decls \cup Plain
Entities == Rows \cup Plain

Frame(k, e) == [k |-> k, e |-> e]
Top(t) == stack[t][Len(stack[t])]
Pop(t) == SubSeq(stack[t], 1, Len(stack[t]) - 1)
Free(t) == IF stack[t] = <<>> THEN TRUE ELSE Top(t).k = "call"
Own(t, r) == \E i \in 1..Len(stack[t]) : stack[t][i] = Frame("call", r)
Others(t, r) == \E u \in Threads \ {t} : Own(u, r)
Inside(t) == \E i \in 1..Len(stack[t]) : stack[t][i].k = "call"
Waiting(t) == stack[t] # <<>> /\ Top(t).k \in {"undeclare", "close"}

\* The program's part, read as EntityLifecycleService reads it.
WaitsOn(t) == IF ~Waiting(t) \/ (Inside(t) /\ ~InsideWaits) THEN {}
              ELSE IF Top(t).k = "undeclare"
                   THEN {u \in Threads \ {t} : Own(u, Top(t).e)}
                   ELSE {u \in Threads \ {t} : \E r \in Rows : Own(u, r)}
RECURSIVE Reach(_, _)
Reach(S, n) == IF n = 0 THEN S ELSE Reach(S \cup UNION {WaitsOn(u) : u \in S}, n - 1)
Cycle == \E t \in Threads : t \in Reach(WaitsOn(t), Cardinality(Threads))

\* The door takes an end of a live row; without EndOnce, of an ended one again. Past two
\* drops owed or made the checks read nothing more, which keeps the exploration finite.
Endable(r) == \/ row[r] = "live"
              \/ ~EndOnce /\ row[r] = "ended" /\ owed[r] + drops[r] < 2

\* Whether the façade's wait for row r of the end thread t waits in is over.
WaitDone(t, r) ==
    IF Inside(t) /\ InsideSkips
    THEN IF InsideWaits THEN ~Others(t, r) /\ (owed[r] = 0 \/ Own(t, r)) ELSE TRUE
    ELSE ~LatchWait \/ ((\A u \in Threads : ~Own(u, r)) /\ owed[r] = 0)

\* The end the service says waits for other threads.
Waits(t) == ~(Inside(t) /\ ~InsideWaits)

Init == /\ session = "open"
        /\ row = [e \in Entities |-> "none"]
        /\ handle = [e \in Handled |-> "none"]
        /\ stack = [t \in Threads |-> <<>>]
        /\ owed = [r \in Rows |-> 0]
        /\ drops = [r \in Rows |-> 0]
        /\ said = [t \in Threads |-> "none"]
        /\ cause = [e \in Entities |-> "none"]
        /\ late = FALSE
        /\ early = FALSE
        /\ returned = [r \in Rows |-> FALSE]
        /\ calls = [r \in Rows |-> 0]

\* An ask to declare, or a get: a row of the core's table, or a refusal whose closure the
\* façade drops before the call returns.
Declare(t, e) ==
    /\ Free(t) /\ row[e] = "none"
    /\ IF session = "open" \/ ~RefuseClosed
       THEN /\ row' = [row EXCEPT ![e] = "live"]
            /\ handle' = IF e \in Handled THEN [handle EXCEPT ![e] = "held"] ELSE handle
            /\ said' = [said EXCEPT ![t] = "OK"]
            /\ UNCHANGED drops
       ELSE /\ row' = [row EXCEPT ![e] = "refused"]
            /\ drops' = IF e \in Rows THEN [drops EXCEPT ![e] = 1] ELSE drops
            /\ said' = [said EXCEPT ![t] = "CLOSED"]
            /\ UNCHANGED handle
    /\ UNCHANGED <<session, stack, owed, cause, late, early, returned, calls>>

\* The façade moves the handle out and posts ended(handle) through the door.
Undeclare(t, e) ==
    /\ Free(t) /\ handle[e] # "none"
    /\ handle' = [handle EXCEPT ![e] = "moved"]
    /\ CASE handle[e] = "moved" ->
              /\ said' = [said EXCEPT ![t] = "UNKNOWN"]
              /\ UNCHANGED <<row, stack, owed, cause>>
         [] e \in Plain ->
              /\ said' = [said EXCEPT ![t] = IF row[e] = "live" THEN "OK" ELSE "CLOSED"]
              /\ row' = [row EXCEPT ![e] = "ended"]
              /\ cause' = IF row[e] = "live" THEN [cause EXCEPT ![e] = "undeclare"] ELSE cause
              /\ UNCHANGED <<stack, owed>>
         [] OTHER ->
              /\ row' = IF Endable(e) THEN [row EXCEPT ![e] = "ended"] ELSE row
              /\ owed' = IF Endable(e) THEN [owed EXCEPT ![e] = @ + 1] ELSE owed
              /\ cause' = IF row[e] = "live" THEN [cause EXCEPT ![e] = "undeclare"] ELSE cause
              /\ stack' = [stack EXCEPT ![t] = Append(@, Frame("undeclare", e))]
              /\ UNCHANGED said
    /\ ProgramOrder => ~Cycle'
    /\ UNCHANGED <<session, drops, late, early, returned, calls>>

\* The close is an ask: the door ends every row and every handle of the session at once.
BeginClose(t) ==
    /\ Free(t)
    /\ IF session = "closed"
       THEN /\ said' = [said EXCEPT ![t] = "OK"]
            /\ UNCHANGED <<session, row, stack, owed, cause>>
       ELSE /\ session' = "closing"
            /\ row' = [e \in Entities |->
                         IF e \in Rows THEN IF Endable(e) THEN "ended" ELSE row[e]
                         ELSE IF row[e] = "live" THEN "ended" ELSE row[e]]
            /\ owed' = [r \in Rows |-> IF Endable(r) THEN owed[r] + 1 ELSE owed[r]]
            /\ cause' = [e \in Entities |-> IF row[e] = "live" THEN "close" ELSE cause[e]]
            /\ stack' = [stack EXCEPT ![t] = Append(@, Frame("close", t))]
            /\ UNCHANGED said
    /\ ProgramOrder => ~Cycle'
    /\ UNCHANGED <<handle, drops, late, early, returned, calls>>

\* The façade's wait ends and the undeclaration or the close returns.
ReturnWait(t) ==
    /\ Waiting(t)
    /\ LET f == Top(t)
           ended == IF f.k = "undeclare" THEN {f.e} ELSE {r \in Rows : row[r] = "ended"}
       IN /\ IF f.k = "undeclare"
             THEN WaitDone(t, f.e)
             ELSE \A r \in Rows : row[r] # "live" /\ (row[r] = "ended" => WaitDone(t, r))
          /\ said' = [said EXCEPT ![t] =
                        IF f.k = "close" \/ cause[f.e] = "undeclare" THEN "OK" ELSE "CLOSED"]
          /\ session' = IF f.k = "close" THEN "closed" ELSE session
          /\ returned' = [r \in Rows |-> returned[r] \/ r \in ended]
          /\ late' = \/ late
                     \/ Waits(t) /\ \E r \in ended :
                            Others(t, r) \/ (owed[r] > 0 /\ ~Own(t, r))
    /\ stack' = [stack EXCEPT ![t] = Pop(t)]
    /\ UNCHANGED <<row, handle, owed, drops, cause, early, calls>>

\* An output of the core: a call of r's callback, pinned in its row, run on thread t.
Deliver(t, r) ==
    /\ Free(t) /\ Len(stack[t]) < MaxDepth /\ calls[r] < MaxCalls
    /\ \/ row[r] = "live"
       \/ ~StopAtEnd /\ row[r] = "ended"
    /\ stack' = [stack EXCEPT ![t] = Append(@, Frame("call", r))]
    /\ calls' = [calls EXCEPT ![r] = @ + 1]
    /\ late' = (late \/ returned[r] \/ drops[r] > 0)
    /\ UNCHANGED <<session, row, handle, owed, drops, said, cause, early, returned>>

\* The call returns and lets its pin go.
CallEnd(t) ==
    /\ stack[t] # <<>> /\ Top(t).k = "call"
    /\ stack' = [stack EXCEPT ![t] = Pop(t)]
    /\ UNCHANGED <<session, row, handle, owed, drops, said, cause, late, early, returned, calls>>

\* The façade drops the closure an end owes.
RunDrop(r) ==
    /\ owed[r] > 0
    /\ LastRelease => \A u \in Threads : ~Own(u, r)
    /\ owed' = [owed EXCEPT ![r] = @ - 1]
    /\ drops' = [drops EXCEPT ![r] = @ + 1]
    /\ early' = (early \/ \E u \in Threads : Own(u, r))
    /\ UNCHANGED <<session, row, handle, stack, said, cause, late, returned, calls>>

\* A get's Final or its timeout, an input of the door.
GetEnd(g, c) ==
    /\ Endable(g)
    /\ row' = [row EXCEPT ![g] = "ended"]
    /\ owed' = [owed EXCEPT ![g] = @ + 1]
    /\ cause' = IF row[g] = "live" THEN [cause EXCEPT ![g] = c] ELSE cause
    /\ UNCHANGED <<session, handle, stack, drops, said, late, early, returned, calls>>

Next == \/ \E t \in Threads :
              \/ \E e \in Entities : Declare(t, e)
              \/ \E e \in Handled : Undeclare(t, e)
              \/ \E r \in Rows : Deliver(t, r)
              \/ CallEnd(t) \/ ReturnWait(t) \/ BeginClose(t)
        \/ \E r \in Rows : RunDrop(r)
        \/ \E g \in Gets, c \in {"final", "timeout"} : GetEnd(g, c)

Spec == Init /\ [][Next]_vars

LiveSpec == /\ Spec
            /\ \A t \in Threads : WF_vars(CallEnd(t)) /\ WF_vars(ReturnWait(t))
            /\ \A r \in Rows : WF_vars(RunDrop(r))
            /\ \A g \in Gets : WF_vars(GetEnd(g, "timeout"))

(* What the promise says, each as a check *)

\* No call of a row begins after an end of it returned, or after its closure was dropped;
\* an end that waits returns with no call of its rows running on another thread and their
\* closures dropped, but for the caller's own call.
NothingAfterEnd == ~late

\* A closure is dropped at most once.
DropOnce == \A r \in Rows : drops[r] <= 1

\* A closure is dropped with no call of its row running.
DropAfterCalls == ~early

\* Once a close has begun no row is live.
ClosedHoldsNothing == session # "open" => \A e \in Entities : row[e] # "live"

\* Every undeclaration and close returns, every drop owed is made, every get ends. The gets are
\* picked out of the rows, which no configuration leaves empty: TLC refuses a property that
\* quantifies over an empty set, and some configurations have no get.
Ends == /\ \A t \in Threads : Waiting(t) ~> ~Waiting(t)
        /\ \A r \in Rows : /\ (owed[r] > 0) ~> (owed[r] = 0)
                          /\ (r \in Gets /\ row[r] = "live") ~> (row[r] # "live")

Service == INSTANCE EntityLifecycleService WITH
    life <- [e \in Entities |->
               IF e \in Rows /\ row[e] = "ended"
               THEN IF drops[e] > 0 THEN "ended" ELSE "ending"
               ELSE row[e]]

Refines == Service!LiveSpec

=============================================================================
