------------------------- MODULE StandingDeliveries -------------------------
\* How a session's deliveries hold a let-go deferred behind every call in flight when the read
\* task's thread stands: its hand-outs of a read's records count no delivery in or out, each
\* marked in flight by one store and parked by another, after which the thread reads what is
\* owed (crates/wz-capi-coop/src/engine/deliveries.rs, Deliveries::hand, unpark, park, defer and
\* pay_owed; docs/design/receive-one-reader.md, section 8.10).
\*
\* Three threads: S, the standing thread, parked between hand-outs and handing while one runs; N,
\* a thread whose delivery is counted in and out (Deliveries::within); D, a thread that defers
\* let-goes one after another and after each waits until none is owed (Session::join_owed). A
\* payer is S as it parks, N as it is counted out last, and D where it finds no delivery in
\* flight: it takes the list under its lock, or the one let-go it defers, and runs what it took.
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
\*   Every access of handing, active and owed is sequentially consistent (SeqCst in the code), so
\*     an interleaving of whole accesses is every behaviour; the list and what a payer took are
\*     reached under the lock alone.
\*   A thread that stands is the only one that writes handing, and reads its own mark without
\*     ordering; a hand-out inside its own (a put of a callback's to the session's subscribers)
\*     marks and parks nothing, which the code's tests hold and this model does not take.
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
    ParkStoresFirst,      \* the park stores S parked before it reads what is owed
    ParkReadsOwed,        \* the park reads what is owed, and goes to pay where one is
    DeferCountsFirst,     \* a deferral counts its let-go owed before it reads what is in flight
    InFlightReadsHanding, \* whether a delivery is in flight reads S's mark beside the count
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
    handing,  \* S while a hand-out of S's runs, None while S is parked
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

vars == <<handing, active, owed, list, lock, pc, made, seen, taken, deferred, runs, inCall, heldBy>>

Home(t) == CASE t = S -> "parked" [] t = N -> "idle" [] OTHER -> "wait"

Init ==
    /\ handing = None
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
\* S: its hand-out marked in flight before the first callback (Deliveries::unpark).
Unpark ==
    /\ pc[S] = "parked"
    /\ made[S] < Calls
    /\ handing' = S
    /\ inCall' = inCall \cup {S}
    /\ made' = [made EXCEPT ![S] = @ + 1]
    /\ Go(S, "handing")
    /\ UNCHANGED <<active, owed, list, lock, seen, taken, deferred, runs, heldBy>>

\* Its last callback returned and the park begins (Deliveries::park): the mark taken down, then
\* what is owed read; without the part, read first.
EndHandOut ==
    /\ pc[S] = "handing"
    /\ inCall' = inCall \ {S}
    /\ heldBy' = Ended(S)
    /\ IF ParkStoresFirst
         THEN /\ handing' = None
              /\ Go(S, "parkRead")
              /\ UNCHANGED seen
         ELSE /\ seen' = [seen EXCEPT ![S] = owed > 0]
              /\ Go(S, "parkStore")
              /\ UNCHANGED handing
    /\ UNCHANGED <<active, owed, list, lock, made, taken, deferred, runs>>

ParkRead ==
    /\ pc[S] = "parkRead"
    /\ Go(S, IF ParkReadsOwed /\ owed > 0 THEN "lock" ELSE "parked")
    /\ UNCHANGED <<handing, active, owed, list, lock, made, seen, taken, deferred, runs, inCall,
                   heldBy>>

ParkStore ==
    /\ pc[S] = "parkStore"
    /\ handing' = None
    /\ Go(S, IF ParkReadsOwed /\ seen[S] THEN "lock" ELSE "parked")
    /\ UNCHANGED <<active, owed, list, lock, made, seen, taken, deferred, runs, inCall, heldBy>>

-----------------------------------------------------------------------------
\* N: a delivery counted in (Deliveries::enter) and out (Deliveries::leave).
Enter ==
    /\ pc[N] = "idle"
    /\ made[N] < Calls
    /\ active' = active + 1
    /\ inCall' = inCall \cup {N}
    /\ made' = [made EXCEPT ![N] = @ + 1]
    /\ Go(N, "within")
    /\ UNCHANGED <<handing, owed, list, lock, seen, taken, deferred, runs, heldBy>>

Leave ==
    /\ pc[N] = "within"
    /\ active' = active - 1
    /\ inCall' = inCall \ {N}
    /\ heldBy' = Ended(N)
    /\ Go(N, "leaveRead")
    /\ UNCHANGED <<handing, owed, list, lock, made, seen, taken, deferred, runs>>

\* Read after the count went down, every count down taken as the last.
LeaveRead ==
    /\ pc[N] = "leaveRead"
    /\ Go(N, IF owed > 0 THEN "lock" ELSE "idle")
    /\ UNCHANGED <<handing, active, owed, list, lock, made, seen, taken, deferred, runs, inCall,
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
    /\ UNCHANGED <<handing, active, list, lock, made, seen, taken, runs, inCall>>

\* Whether t read no delivery in flight: the count at none, and S parked (none_in_flight).
NoneInFlight(t) == seen[t] /\ (~InFlightReadsHanding \/ handing = None)

\* Under the lock: the let-go run at once where none is in flight, else linked.
DeferDecide ==
    /\ pc[D] = "readHanding"
    /\ taken' = [taken EXCEPT ![D] = IF NoneInFlight(D) THEN {deferred} ELSE {}]
    /\ list' = IF NoneInFlight(D) THEN list ELSE list \cup {deferred}
    /\ Go(D, IF RunOutsideLock THEN "unlock" ELSE "run")
    /\ UNCHANGED <<handing, active, owed, lock, made, seen, deferred, runs, inCall, heldBy>>

UnlockD ==
    /\ pc[D] = "unlock"
    /\ lock' = None
    /\ owed' = IF DeferCountsFirst THEN owed ELSE owed + 1
    /\ Go(D, IF RunOutsideLock THEN "run" ELSE "wait")
    /\ UNCHANGED <<handing, active, list, made, seen, taken, deferred, runs, inCall, heldBy>>

\* A wait for what is owed returns once none is (Deliveries::wait_let_go).
Wait ==
    /\ pc[D] = "wait"
    /\ owed = 0
    /\ Go(D, IF deferred < Lets THEN "idle" ELSE "done")
    /\ UNCHANGED <<handing, active, owed, list, lock, made, seen, taken, deferred, runs, inCall,
                   heldBy>>

-----------------------------------------------------------------------------
\* A payer's way (Deliveries::pay_owed), and D's lock and count read as it defers.
Lock(t) ==
    /\ pc[t] = "lock"
    /\ lock = None
    /\ lock' = t
    /\ Go(t, "readActive")
    /\ UNCHANGED <<handing, active, owed, list, made, seen, taken, deferred, runs, inCall, heldBy>>

ReadActive(t) ==
    /\ pc[t] = "readActive"
    /\ seen' = [seen EXCEPT ![t] = active = 0]
    /\ Go(t, "readHanding")
    /\ UNCHANGED <<handing, active, owed, list, lock, made, taken, deferred, runs, inCall, heldBy>>

\* The list taken where none is in flight: out of it under the lock, or, without the part, only
\* read there and taken out as it runs.
Take(t) ==
    /\ pc[t] = "readHanding"
    /\ taken' = [taken EXCEPT ![t] = IF NoneInFlight(t) THEN list ELSE {}]
    /\ list' = IF NoneInFlight(t) /\ TakeWhole THEN {} ELSE list
    /\ Go(t, IF RunOutsideLock THEN "unlock" ELSE "run")
    /\ UNCHANGED <<handing, active, owed, lock, made, seen, deferred, runs, inCall, heldBy>>

Unlock(t) ==
    /\ pc[t] = "unlock"
    /\ lock' = None
    /\ Go(t, IF RunOutsideLock THEN "run" ELSE Home(t))
    /\ UNCHANGED <<handing, active, owed, list, made, seen, taken, deferred, runs, inCall, heldBy>>

\* What t took runs, and is paid (Deliveries::paid).
Run(t) ==
    /\ pc[t] = "run"
    /\ runs' = [n \in Lettings |-> IF n \in taken[t] THEN runs[n] + 1 ELSE runs[n]]
    /\ owed' = owed - Cardinality(taken[t])
    /\ list' = list \ taken[t]
    /\ taken' = [taken EXCEPT ![t] = {}]
    /\ Go(t, IF RunOutsideLock THEN Home(t) ELSE "unlock")
    /\ UNCHANGED <<handing, active, lock, made, seen, deferred, inCall, heldBy>>

-----------------------------------------------------------------------------
StepS == Unpark \/ EndHandOut \/ ParkRead \/ ParkStore
         \/ Lock(S) \/ ReadActive(S) \/ Take(S) \/ Unlock(S) \/ Run(S)
StepN == Enter \/ Leave \/ LeaveRead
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
PayPath == {"parkRead", "parkStore", "leaveRead", "lock", "readActive", "readHanding", "unlock",
            "run"}

Bounded == list # {} => inCall # {} \/ \E t \in Payers : pc[t] \in PayPath

Paid == \A n \in Lettings : deferred >= n ~> runs[n] > 0

=============================================================================
