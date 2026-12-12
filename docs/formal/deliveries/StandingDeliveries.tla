------------------------- MODULE StandingDeliveries -------------------------
\* How a session's deliveries hold a let-go deferred behind every call in flight when the read
\* task's thread stands: a hand-out of its takes the owner's place where it is free, uncounted,
\* and parks by letting it go, after which the thread reads what is owed; where the place is held,
\* the hand-out is counted in and out as any delivery is (crates/wz-capi-coop/src/engine/
\* deliveries.rs, Deliveries::hand, unpark, park, defer and pay_owed; docs/design/
\* receive-one-reader.md, section 8.10).
\*
\* Three threads: S, the standing thread, parked between hand-outs and handing while one runs; N,
\* a thread whose delivery is counted in and out and takes the owner's place where it is free
\* (Deliveries::within); D, a thread that defers let-goes one after another and after each waits
\* until none is owed (Session::join_owed). A payer is S as it parks, S or N as it is counted out
\* last, and D where it finds no delivery in flight: it takes the list under its lock, or the one
\* let-go it defers, and runs what it took.
\*
\* What it keeps:
\*   Protected       no let-go runs while a call in flight when it was counted owed still runs;
\*   RunOnce         every let-go runs at most once;
\*   NoPayUnderLock  no payer runs a let-go holding the list's lock;
\*   Bounded         a let-go linked is never left with no call in flight and no payer on its
\*                   way: a wait for what is owed lasts the calls in flight when it was deferred,
\*                   one hand-out on S, and never a parked thread's wait for its next read;
\*   Paid            under fairness, every let-go deferred runs.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   Every access of the owner's place, active and owed is sequentially consistent (SeqCst in the
\*     code), so an interleaving of whole accesses is every behaviour; the list and what a payer
\*     took are reached under the lock alone.
\*   A counted delivery that finds the owner's place held takes a place beside it, or a link in
\*     the list, as it takes none here; a counted S takes none. A hand-out inside S's own (a put
\*     of a callback's to the session's subscribers) finds the place its own and is no delivery,
\*     which the code's tests hold and this model does not take.
\*   The rows a hand-out calls are pinned before it is marked, and held by their own count of
\*     calls (CallLatch), which no let-go here reaches.
\*   A let-go owed by a guard (Deliveries::owe) is paid as it drops, outside this protocol.
\*
\* zenoh-pico, the same case: an undeclaration waits on the subscriber's sync group, which the copy
\* of the subscriptions one message's hand-out took holds until that hand-out ends
\* (src/net/primitives.c @ _z_undeclare_subscriber, src/session/subscription.c @
\* _z_trigger_subscriptions_impl). Its bound is one message's hand-out, as Bounded states here.
EXTENDS Naturals, FiniteSets

CONSTANTS
    Calls,                \* the hand-outs S makes and the deliveries N makes (bounds the exploration)
    Lets,                 \* the let-goes D defers, one after another
    ParkStoresFirst,      \* the park lets the owner's place go before it reads what is owed
    ParkReadsOwed,        \* the park reads what is owed, and goes to pay where one is
    DeferCountsFirst,     \* a deferral counts its let-go owed before it reads what is in flight
    InFlightReadsOwner,   \* whether a delivery is in flight reads the owner's place beside the count
    TakeWhole,            \* a payer takes the whole list out under the lock
    RunOutsideLock        \* a payer runs what it took with no lock held

S == "standing"
N == "other"
D == "deferrer"
None == "none"
Payers == {S, N}
Threads == {S, N, D}
Lettings == 1..Lets

VARIABLES
    owner,    \* the thread in the owner's place, or None
    active,   \* the deliveries counted in
    owed,     \* the let-goes owed and not yet run
    list,     \* the let-goes linked
    lock,     \* the thread that holds the list's lock, or None
    pc,       \* where each thread stands in its protocol
    made,     \* the hand-outs S made and the deliveries N made
    seen,     \* what each thread last read: what is owed (S's park), or the count at none (a payer)
    taken,    \* the let-goes each thread took to run
    deferred, \* the let-goes D deferred so far
    runs,     \* how often each let-go ran
    inCall,   \* the threads whose call runs now
    heldBy    \* of each let-go, the threads whose call ran when it was counted owed, and runs still

vars == <<owner, active, owed, list, lock, pc, made, seen, taken, deferred, runs, inCall, heldBy>>

Home(t) == CASE t = S -> "parked" [] t = N -> "idle" [] OTHER -> "wait"

Init ==
    /\ owner = None
    /\ active = 0
    /\ owed = 0
    /\ list = {}
    /\ lock = None
    /\ pc = [t \in Threads |-> IF t = S THEN "parked" ELSE "idle"]
    /\ made = [t \in Payers |-> 0]
    /\ seen = [t \in Threads |-> FALSE]
    /\ taken = [t \in Threads |-> {}]
    /\ deferred = 0
    /\ runs = [n \in Lettings |-> 0]
    /\ inCall = {}
    /\ heldBy = [n \in Lettings |-> {}]

\* The calls of t that ran when a let-go was counted owed have ended.
Ended(t) == [n \in Lettings |-> heldBy[n] \ {t}]

Go(t, where) == pc' = [pc EXCEPT ![t] = where]

-----------------------------------------------------------------------------
\* S: a hand-out begins (Deliveries::unpark): the owner's place taken, uncounted, where it is
\* free, and else a delivery counted in.
Unpark ==
    /\ pc[S] = "parked"
    /\ made[S] < Calls
    /\ inCall' = inCall \cup {S}
    /\ made' = [made EXCEPT ![S] = @ + 1]
    /\ IF owner = None
         THEN /\ owner' = S
              /\ Go(S, "handing")
              /\ UNCHANGED active
         ELSE /\ active' = active + 1
              /\ Go(S, "counted")
              /\ UNCHANGED owner
    /\ UNCHANGED <<owed, list, lock, seen, taken, deferred, runs, heldBy>>

\* A counted hand-out of S's ends, counted out (Deliveries::leave).
LeaveCounted ==
    /\ pc[S] = "counted"
    /\ active' = active - 1
    /\ inCall' = inCall \ {S}
    /\ heldBy' = Ended(S)
    /\ Go(S, "leaveRead")
    /\ UNCHANGED <<owner, owed, list, lock, made, seen, taken, deferred, runs>>

\* Its last callback returned and the park begins (Deliveries::park): the owner's place let go
\* of, then what is owed read; without the part, read first.
EndHandOut ==
    /\ pc[S] = "handing"
    /\ inCall' = inCall \ {S}
    /\ heldBy' = Ended(S)
    /\ IF ParkStoresFirst
         THEN /\ owner' = None
              /\ Go(S, "parkRead")
              /\ UNCHANGED seen
         ELSE /\ seen' = [seen EXCEPT ![S] = owed > 0]
              /\ Go(S, "parkStore")
              /\ UNCHANGED owner
    /\ UNCHANGED <<active, owed, list, lock, made, taken, deferred, runs>>

ParkRead ==
    /\ pc[S] = "parkRead"
    /\ Go(S, IF ParkReadsOwed /\ owed > 0 THEN "lock" ELSE "parked")
    /\ UNCHANGED <<owner, active, owed, list, lock, made, seen, taken, deferred, runs, inCall,
                   heldBy>>

ParkStore ==
    /\ pc[S] = "parkStore"
    /\ owner' = None
    /\ Go(S, IF ParkReadsOwed /\ seen[S] THEN "lock" ELSE "parked")
    /\ UNCHANGED <<active, owed, list, lock, made, seen, taken, deferred, runs, inCall, heldBy>>

-----------------------------------------------------------------------------
\* N: a delivery counted in, then the owner's place taken where it is free (Deliveries::enter);
\* the place let go of, then counted out (Deliveries::leave).
Enter ==
    /\ pc[N] = "idle"
    /\ made[N] < Calls
    /\ active' = active + 1
    /\ inCall' = inCall \cup {N}
    /\ made' = [made EXCEPT ![N] = @ + 1]
    /\ Go(N, "taking")
    /\ UNCHANGED <<owner, owed, list, lock, seen, taken, deferred, runs, heldBy>>

TakeOwner ==
    /\ pc[N] = "taking"
    /\ owner' = IF owner = None THEN N ELSE owner
    /\ Go(N, "within")
    /\ UNCHANGED <<active, owed, list, lock, made, seen, taken, deferred, runs, inCall, heldBy>>

Leave ==
    /\ pc[N] = "within"
    /\ owner' = IF owner = N THEN None ELSE owner
    /\ inCall' = inCall \ {N}
    /\ heldBy' = Ended(N)
    /\ Go(N, "counting")
    /\ UNCHANGED <<active, owed, list, lock, made, seen, taken, deferred, runs>>

CountOut ==
    /\ pc[N] = "counting"
    /\ active' = active - 1
    /\ Go(N, "leaveRead")
    /\ UNCHANGED <<owner, owed, list, lock, made, seen, taken, deferred, runs, inCall, heldBy>>

\* Read after the count went down, every count down taken as the last.
LeaveRead(t) ==
    /\ pc[t] = "leaveRead"
    /\ Go(t, IF owed > 0 THEN "lock" ELSE Home(t))
    /\ UNCHANGED <<owner, active, owed, list, lock, made, seen, taken, deferred, runs, inCall,
                   heldBy>>

-----------------------------------------------------------------------------
\* D: a let-go deferred (Deliveries::defer); without the part, counted owed after the lock.
Defer ==
    /\ pc[D] = "idle"
    /\ deferred < Lets
    /\ deferred' = deferred + 1
    /\ heldBy' = [heldBy EXCEPT ![deferred + 1] = inCall]
    /\ owed' = IF DeferCountsFirst THEN owed + 1 ELSE owed
    /\ Go(D, "lock")
    /\ UNCHANGED <<owner, active, list, lock, made, seen, taken, runs, inCall>>

\* Whether t read no delivery in flight: the count at none, and the owner's place free
\* (none_in_flight).
NoneInFlight(t) == seen[t] /\ (~InFlightReadsOwner \/ owner = None)

\* Under the lock: the let-go run at once where none is in flight, else linked.
DeferDecide ==
    /\ pc[D] = "readHanding"
    /\ taken' = [taken EXCEPT ![D] = IF NoneInFlight(D) THEN {deferred} ELSE {}]
    /\ list' = IF NoneInFlight(D) THEN list ELSE list \cup {deferred}
    /\ Go(D, IF RunOutsideLock THEN "unlock" ELSE "run")
    /\ UNCHANGED <<owner, active, owed, lock, made, seen, deferred, runs, inCall, heldBy>>

UnlockD ==
    /\ pc[D] = "unlock"
    /\ lock' = None
    /\ owed' = IF DeferCountsFirst THEN owed ELSE owed + 1
    /\ Go(D, IF RunOutsideLock THEN "run" ELSE "wait")
    /\ UNCHANGED <<owner, active, list, made, seen, taken, deferred, runs, inCall, heldBy>>

\* A wait for what is owed returns once none is (Deliveries::wait_let_go).
Wait ==
    /\ pc[D] = "wait"
    /\ owed = 0
    /\ Go(D, IF deferred < Lets THEN "idle" ELSE "done")
    /\ UNCHANGED <<owner, active, owed, list, lock, made, seen, taken, deferred, runs, inCall,
                   heldBy>>

-----------------------------------------------------------------------------
\* A payer's way (Deliveries::pay_owed), and D's lock and count read as it defers.
Lock(t) ==
    /\ pc[t] = "lock"
    /\ lock = None
    /\ lock' = t
    /\ Go(t, "readActive")
    /\ UNCHANGED <<owner, active, owed, list, made, seen, taken, deferred, runs, inCall, heldBy>>

ReadActive(t) ==
    /\ pc[t] = "readActive"
    /\ seen' = [seen EXCEPT ![t] = active = 0]
    /\ Go(t, "readHanding")
    /\ UNCHANGED <<owner, active, owed, list, lock, made, taken, deferred, runs, inCall, heldBy>>

\* The list taken where none is in flight: out of it under the lock, or, without the part, only
\* read there and taken out as it runs.
Take(t) ==
    /\ pc[t] = "readHanding"
    /\ taken' = [taken EXCEPT ![t] = IF NoneInFlight(t) THEN list ELSE {}]
    /\ list' = IF NoneInFlight(t) /\ TakeWhole THEN {} ELSE list
    /\ Go(t, IF RunOutsideLock THEN "unlock" ELSE "run")
    /\ UNCHANGED <<owner, active, owed, lock, made, seen, deferred, runs, inCall, heldBy>>

Unlock(t) ==
    /\ pc[t] = "unlock"
    /\ lock' = None
    /\ Go(t, IF RunOutsideLock THEN "run" ELSE Home(t))
    /\ UNCHANGED <<owner, active, owed, list, made, seen, taken, deferred, runs, inCall, heldBy>>

\* What t took runs, and is paid (Deliveries::paid).
Run(t) ==
    /\ pc[t] = "run"
    /\ runs' = [n \in Lettings |-> IF n \in taken[t] THEN runs[n] + 1 ELSE runs[n]]
    /\ owed' = owed - Cardinality(taken[t])
    /\ list' = list \ taken[t]
    /\ taken' = [taken EXCEPT ![t] = {}]
    /\ Go(t, IF RunOutsideLock THEN Home(t) ELSE "unlock")
    /\ UNCHANGED <<owner, active, lock, made, seen, deferred, inCall, heldBy>>

-----------------------------------------------------------------------------
StepS == Unpark \/ EndHandOut \/ ParkRead \/ ParkStore \/ LeaveCounted \/ LeaveRead(S)
         \/ Lock(S) \/ ReadActive(S) \/ Take(S) \/ Unlock(S) \/ Run(S)
StepN == Enter \/ TakeOwner \/ Leave \/ CountOut \/ LeaveRead(N)
         \/ Lock(N) \/ ReadActive(N) \/ Take(N) \/ Unlock(N) \/ Run(N)
StepD == Defer \/ Lock(D) \/ ReadActive(D) \/ DeferDecide \/ UnlockD \/ Run(D) \/ Wait

Next == StepS \/ StepN \/ StepD

Spec == Init /\ [][Next]_vars

LiveSpec == Spec /\ WF_vars(StepS) /\ WF_vars(StepN) /\ WF_vars(StepD)

-----------------------------------------------------------------------------
Protected == \A t \in Threads : pc[t] = "run" => \A n \in taken[t] : heldBy[n] = {}

RunOnce == \A n \in Lettings : runs[n] <= 1

NoPayUnderLock == \A t \in Threads : pc[t] = "run" /\ taken[t] # {} => lock # t

\* Where a payer is on its way to the list.
PayPath == {"parkRead", "parkStore", "counting", "leaveRead", "lock", "readActive", "readHanding",
            "unlock", "run"}

Bounded == list # {} => inCall # {} \/ \E t \in Payers : pc[t] \in PayPath

Paid == \A n \in Lettings : deferred >= n ~> runs[n] > 0

=============================================================================
