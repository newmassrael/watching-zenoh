---------------------------- MODULE Deliveries ----------------------------
\* How a session's deliveries hold a let-go deferred behind every call in flight: a delivery that
\* finds the owner's place free takes it, uncounted, and parks by letting it go, after which its
\* thread reads what is owed; one that finds the place held is counted in and out beside the owner,
\* and the last one out reads what is owed (crates/wz-capi-coop/src/engine/deliveries.rs,
\* Deliveries::within, take_place, enter, leave, park, defer and pay_owed; docs/design/
\* receive-one-reader.md, section 8.10).
\*
\* Three threads: A and B, which deliver, each in the owner's place or beside it, whichever it
\* finds, and one beside the owner makes a delivery inside its own in the place once it is free (a
\* callback's put to the session's subscribers); D, a thread that defers let-goes one after another
\* and after each waits until none is owed (Session::join_owed). A payer is A or B as it parks or
\* is counted out last, and D where it finds no delivery in flight: it takes the list under its
\* lock, or the one let-go it defers, and runs what it took.
\*
\* What it keeps:
\*   Protected       no let-go runs while a call in flight when it was counted owed still runs;
\*   RunOnce         every let-go runs at most once;
\*   NoPayUnderLock  no payer runs a let-go holding the list's lock;
\*   Bounded         a let-go linked is never left with no call in flight and no payer on its
\*                   way: a wait for what is owed lasts the calls in flight when it was deferred,
\*                   and never a parked thread's wait for its next read;
\*   Paid            under fairness, every let-go deferred runs.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   Every access of the owner's place, active and owed is sequentially consistent (SeqCst in the
\*     code), so an interleaving of whole accesses is every behaviour; the list and what a payer
\*     took are reached under the lock alone.
\*   A delivery beside the owner takes a place there, or a link in the list, as it takes none here.
\*     One made inside a delivery in the owner's place finds the place its own and is no delivery,
\*     which the code's tests hold and this model does not take.
\*   The rows a delivery calls are pinned before it is marked, and held by their own count of
\*     calls (CallLatch), which no let-go here reaches.
\*   A let-go owed by a guard (Deliveries::owe) is paid as it drops, outside this protocol.
\*
\* zenoh-pico, the same case: an undeclaration waits on the subscriber's sync group, which the copy
\* of the subscriptions one message's hand-out took holds until that hand-out ends
\* (src/net/primitives.c @ _z_undeclare_subscriber, src/session/subscription.c @
\* _z_trigger_subscriptions_impl). Its bound is one message's hand-out, as Bounded states here.
EXTENDS Naturals, FiniteSets

CONSTANTS
    Calls,                \* the deliveries A and B make each (bounds the exploration)
    Lets,                 \* the let-goes D defers, one after another
    ParkStoresFirst,      \* the park lets the owner's place go before it reads what is owed
    ParkReadsOwed,        \* the park reads what is owed, and goes to pay where one is
    DeferCountsFirst,     \* a deferral counts its let-go owed before it reads what is in flight
    InFlightReadsOwner,   \* whether a delivery is in flight reads the owner's place beside the count
    TakeWhole,            \* a payer takes the whole list out under the lock
    RunOutsideLock        \* a payer runs what it took with no lock held

A == "one"
B == "other"
D == "deferrer"
None == "none"
Payers == {A, B}
Threads == {A, B, D}
Lettings == 1..Lets

VARIABLES
    owner,    \* the thread in the owner's place, or None
    active,   \* the deliveries counted in beside the owner
    owed,     \* the let-goes owed and not yet run
    list,     \* the let-goes linked
    lock,     \* the thread that holds the list's lock, or None
    pc,       \* where each thread stands in its protocol
    beside,   \* the threads whose delivery beside the owner is in flight
    made,     \* the deliveries A and B made
    seen,     \* what each thread last read: what is owed (a park), or the count at none (a payer)
    taken,    \* the let-goes each thread took to run
    deferred, \* the let-goes D deferred so far
    runs,     \* how often each let-go ran
    inCall,   \* the threads whose call runs now
    heldBy    \* of each let-go, the threads whose call ran when it was counted owed, and runs still

vars == <<owner, active, owed, list, lock, pc, beside, made, seen, taken, deferred, runs, inCall,
          heldBy>>

\* Where a thread goes on once it paid: D waits, and a thread that paid for a delivery made inside
\* its own goes on with that one.
Home(t) == CASE t = D -> "wait" [] t \in beside -> "counted" [] OTHER -> "idle"

Init ==
    /\ owner = None
    /\ active = 0
    /\ owed = 0
    /\ list = {}
    /\ lock = None
    /\ pc = [t \in Threads |-> "idle"]
    /\ beside = {}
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
\* A delivery begins (Deliveries::take_place): the owner's place taken, uncounted, where it is
\* free, by a thread that delivers not or by one that delivers beside the owner already.
TakePlace(t) ==
    /\ pc[t] \in {"idle", "counted"}
    /\ made[t] < Calls
    /\ owner = None
    /\ owner' = t
    /\ inCall' = inCall \cup {t}
    /\ made' = [made EXCEPT ![t] = @ + 1]
    /\ Go(t, "handing")
    /\ UNCHANGED <<active, owed, list, lock, beside, seen, taken, deferred, runs, heldBy>>

\* The place found held (Deliveries::enter): counted in beside the owner, whoever holds the place by
\* then. A thread beside the owner already is inside its own delivery, and counts none.
FindHeld(t) ==
    /\ pc[t] = "idle"
    /\ made[t] < Calls
    /\ owner # None
    /\ made' = [made EXCEPT ![t] = @ + 1]
    /\ Go(t, "entering")
    /\ UNCHANGED <<owner, active, owed, list, lock, beside, seen, taken, deferred, runs, inCall,
                   heldBy>>

CountIn(t) ==
    /\ pc[t] = "entering"
    /\ active' = active + 1
    /\ beside' = beside \cup {t}
    /\ inCall' = inCall \cup {t}
    /\ Go(t, "counted")
    /\ UNCHANGED <<owner, owed, list, lock, made, seen, taken, deferred, runs, heldBy>>

\* A delivery beside the owner ends, then is counted out; the last one out reads what is owed
\* (Deliveries::leave).
EndBeside(t) ==
    /\ pc[t] = "counted"
    /\ beside' = beside \ {t}
    /\ inCall' = inCall \ {t}
    /\ heldBy' = Ended(t)
    /\ Go(t, "counting")
    /\ UNCHANGED <<owner, active, owed, list, lock, made, seen, taken, deferred, runs>>

CountOut(t) ==
    /\ pc[t] = "counting"
    /\ active' = active - 1
    /\ Go(t, IF active = 1 THEN "leaveRead" ELSE Home(t))
    /\ UNCHANGED <<owner, owed, list, lock, beside, made, seen, taken, deferred, runs, inCall,
                   heldBy>>

LeaveRead(t) ==
    /\ pc[t] = "leaveRead"
    /\ Go(t, IF owed > 0 THEN "lock" ELSE Home(t))
    /\ UNCHANGED <<owner, active, owed, list, lock, beside, made, seen, taken, deferred, runs,
                   inCall, heldBy>>

\* The last callback of the owner's delivery returned and the park begins (Deliveries::park): the
\* place let go of, then what is owed read; without the part, read first. The call of a delivery it
\* was made inside runs on.
EndOwners(t) ==
    /\ pc[t] = "handing"
    /\ inCall' = IF t \in beside THEN inCall ELSE inCall \ {t}
    /\ heldBy' = IF t \in beside THEN heldBy ELSE Ended(t)
    /\ IF ParkStoresFirst
         THEN /\ owner' = None
              /\ Go(t, "parkRead")
              /\ UNCHANGED seen
         ELSE /\ seen' = [seen EXCEPT ![t] = owed > 0]
              /\ Go(t, "parkStore")
              /\ UNCHANGED owner
    /\ UNCHANGED <<active, owed, list, lock, beside, made, taken, deferred, runs>>

ParkRead(t) ==
    /\ pc[t] = "parkRead"
    /\ Go(t, IF ParkReadsOwed /\ owed > 0 THEN "lock" ELSE Home(t))
    /\ UNCHANGED <<owner, active, owed, list, lock, beside, made, seen, taken, deferred, runs,
                   inCall, heldBy>>

ParkStore(t) ==
    /\ pc[t] = "parkStore"
    /\ owner' = None
    /\ Go(t, IF ParkReadsOwed /\ seen[t] THEN "lock" ELSE Home(t))
    /\ UNCHANGED <<active, owed, list, lock, beside, made, seen, taken, deferred, runs, inCall,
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
    /\ UNCHANGED <<owner, active, list, lock, beside, made, seen, taken, runs, inCall>>

\* Whether t read no delivery in flight: the count at none, and the owner's place free
\* (none_in_flight).
NoneInFlight(t) == seen[t] /\ (~InFlightReadsOwner \/ owner = None)

\* Under the lock: the let-go run at once where none is in flight, else linked.
DeferDecide ==
    /\ pc[D] = "readHanding"
    /\ taken' = [taken EXCEPT ![D] = IF NoneInFlight(D) THEN {deferred} ELSE {}]
    /\ list' = IF NoneInFlight(D) THEN list ELSE list \cup {deferred}
    /\ Go(D, IF RunOutsideLock THEN "unlock" ELSE "run")
    /\ UNCHANGED <<owner, active, owed, lock, beside, made, seen, deferred, runs, inCall, heldBy>>

UnlockD ==
    /\ pc[D] = "unlock"
    /\ lock' = None
    /\ owed' = IF DeferCountsFirst THEN owed ELSE owed + 1
    /\ Go(D, IF RunOutsideLock THEN "run" ELSE "wait")
    /\ UNCHANGED <<owner, active, list, beside, made, seen, taken, deferred, runs, inCall, heldBy>>

\* A wait for what is owed returns once none is (Deliveries::wait_let_go).
Wait ==
    /\ pc[D] = "wait"
    /\ owed = 0
    /\ Go(D, IF deferred < Lets THEN "idle" ELSE "done")
    /\ UNCHANGED <<owner, active, owed, list, lock, beside, made, seen, taken, deferred, runs,
                   inCall, heldBy>>

-----------------------------------------------------------------------------
\* A payer's way (Deliveries::pay_owed), and D's lock and count read as it defers.
Lock(t) ==
    /\ pc[t] = "lock"
    /\ lock = None
    /\ lock' = t
    /\ Go(t, "readActive")
    /\ UNCHANGED <<owner, active, owed, list, beside, made, seen, taken, deferred, runs, inCall,
                   heldBy>>

ReadActive(t) ==
    /\ pc[t] = "readActive"
    /\ seen' = [seen EXCEPT ![t] = active = 0]
    /\ Go(t, "readHanding")
    /\ UNCHANGED <<owner, active, owed, list, lock, beside, made, taken, deferred, runs, inCall,
                   heldBy>>

\* The list taken where none is in flight: out of it under the lock, or, without the part, only
\* read there and taken out as it runs.
Take(t) ==
    /\ pc[t] = "readHanding"
    /\ taken' = [taken EXCEPT ![t] = IF NoneInFlight(t) THEN list ELSE {}]
    /\ list' = IF NoneInFlight(t) /\ TakeWhole THEN {} ELSE list
    /\ Go(t, IF RunOutsideLock THEN "unlock" ELSE "run")
    /\ UNCHANGED <<owner, active, owed, lock, beside, made, seen, deferred, runs, inCall, heldBy>>

Unlock(t) ==
    /\ pc[t] = "unlock"
    /\ lock' = None
    /\ Go(t, IF RunOutsideLock THEN "run" ELSE Home(t))
    /\ UNCHANGED <<owner, active, owed, list, beside, made, seen, taken, deferred, runs, inCall,
                   heldBy>>

\* What t took runs, and is paid (Deliveries::paid).
Run(t) ==
    /\ pc[t] = "run"
    /\ runs' = [n \in Lettings |-> IF n \in taken[t] THEN runs[n] + 1 ELSE runs[n]]
    /\ owed' = owed - Cardinality(taken[t])
    /\ list' = list \ taken[t]
    /\ taken' = [taken EXCEPT ![t] = {}]
    /\ Go(t, IF RunOutsideLock THEN Home(t) ELSE "unlock")
    /\ UNCHANGED <<owner, active, lock, beside, made, seen, deferred, inCall, heldBy>>

-----------------------------------------------------------------------------
Pay(t) == Lock(t) \/ ReadActive(t) \/ Take(t) \/ Unlock(t) \/ Run(t)
StepOf(t) == TakePlace(t) \/ FindHeld(t) \/ CountIn(t) \/ EndBeside(t) \/ CountOut(t)
             \/ LeaveRead(t) \/ EndOwners(t) \/ ParkRead(t) \/ ParkStore(t) \/ Pay(t)
StepD == Defer \/ Lock(D) \/ ReadActive(D) \/ DeferDecide \/ UnlockD \/ Run(D) \/ Wait

Next == StepOf(A) \/ StepOf(B) \/ StepD

Spec == Init /\ [][Next]_vars

LiveSpec == Spec /\ WF_vars(StepOf(A)) /\ WF_vars(StepOf(B)) /\ WF_vars(StepD)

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
