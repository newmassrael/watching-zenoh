---- MODULE ConnEvents ----
(***************************************************************************)
(* The connection events of a pico C ABI session, the mechanism the owner  *)
(* decided on 2026-11-28 (docs/adr/0115, D2 of SCE), refining              *)
(* ConnEventsService.                                                      *)
(*                                                                         *)
(* The engine changes a face inside the session lock and reports the       *)
(* change there: it numbers it with the next of one monotone sequence and  *)
(* writes the number into its place's slot of that kind, each place having *)
(* two slots, one for an attach and one for a detach, each holding one     *)
(* change not yet delivered. A thread that ran an engine step then tries   *)
(* to deliver: inside the lock, if no thread is delivering, it takes the   *)
(* change of the least number the slots hold, announces it (it becomes the *)
(* place's "already announced" change) and takes the listeners registered  *)
(* then; it lets the lock go and calls each of them; inside the lock again *)
(* it frees the slot, and takes the next change if the slots hold one, or  *)
(* stops delivering. A detached place is not attached again until its      *)
(* detach is delivered, its slot freed. A listener registers inside the    *)
(* lock: it is handed an attach for each place whose already announced     *)
(* change is an attach, and is put in the table before the lock is let go. *)
(*                                                                         *)
(* The parts, each a constant that is TRUE in the protocol, and each taken *)
(* out by a run that must find what it breaks:                             *)
(*   TwoSlots            a place has a slot for its attach and one for its *)
(*                       detach; without it one slot, written over         *)
(*   HoldUntilDelivered  a detached place is not attached again until its  *)
(*                       detach is delivered                               *)
(*   SeqOrder            a deliverer takes the change of the least number  *)
(*   OneDeliverer        one thread delivers at a time                     *)
(*   ReplayInLock        the history is read inside the lock that puts the *)
(*                       listener in the table; without it after that lock *)
(*                       is let go                                         *)
(*   InsertInLock        the listener is put in the table before the lock  *)
(*                       its history was read in is let go; without it     *)
(*                       after                                             *)
(*   CallOutsideLock     a listener is called with the lock let go         *)
(*   SnapshotAtTake      the listeners a change is delivered to are those  *)
(*                       registered when it is announced, fixed inside the *)
(*                       same lock; without it the table as it stands at   *)
(*                       each call                                         *)
(*   DrainBeforeLeave    a deliverer takes the next change, if the slots   *)
(*                       hold one, before it stops delivering              *)
(* The last two are not named by the decision; the model shows each is     *)
(* needed (SnapshotAtTake for a registration while a delivery is under     *)
(* way, DrainBeforeLeave for a change reported while one is).              *)
(*                                                                         *)
(* made, announcements, done, from and received are history variables: the *)
(* changes in the order of their numbers (the engine keeps the counter,    *)
(* Len(made) here), the order changes were announced, the changes whose    *)
(* delivery ended, each listener's registration point and what each was    *)
(* handed. Every property is stated by them; no runtime keeps them.        *)
(*                                                                         *)
(* Taken as given, for watching-zenoh to show of its engine:               *)
(*   - the session lock is one lock; an engine step, a deliverer's take    *)
(*     and its end, and a registration each run inside it and are one      *)
(*     step here;                                                          *)
(*   - an engine step reports at most one change of a face;                *)
(*   - a delivery is tried by the thread that ran an engine step, after    *)
(*     the step, and by no other;                                          *)
(*   - a listener's callback returns, and may read the faces               *)
(*     (z_info_transports, z_info_links), which takes the session lock;    *)
(*   - a history callback, called inside the lock, does not take it (one   *)
(*     that does waits on itself, as zenoh-pico's does);                   *)
(*   - a change is delivered when every listener it is handed to has       *)
(*     returned, and its slot is freed then.                               *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets, Apalache

CONSTANTS
    \* the places a face is attached at
    \* @type: Set(Str);
    Places,
    \* the listeners that may register
    \* @type: Set(Str);
    Listeners,
    \* the threads that run engine steps and try to deliver
    \* @type: Set(Str);
    Threads,
    \* the most changes the engine reports
    \* @type: Int;
    MaxChanges,
    \* the parts
    \* @type: Bool;
    TwoSlots,
    \* @type: Bool;
    HoldUntilDelivered,
    \* @type: Bool;
    SeqOrder,
    \* @type: Bool;
    OneDeliverer,
    \* @type: Bool;
    ReplayInLock,
    \* @type: Bool;
    InsertInLock,
    \* @type: Bool;
    CallOutsideLock,
    \* @type: Bool;
    SnapshotAtTake,
    \* @type: Bool;
    DrainBeforeLeave

VARIABLES
    \* the history variable: every change reported, in the order of its number
    \* @type: Seq({place: Str, kind: Str});
    made,
    \* each place's two slots, by kind: the number of the change it holds, 0 for none
    \* @type: Str -> (Str -> Int);
    slots,
    \* the already announced state: each place's last announced change, 0 for none
    \* @type: Str -> Int;
    told,
    \* the listeners in the table
    \* @type: Set(Str);
    table,
    \* the thread that holds the session lock across steps: none, or a deliverer without
    \* CallOutsideLock
    \* @type: Set(Str);
    holder,
    \* each thread: idle, attempt (it ran an engine step and tries to deliver), or deliver
    \* @type: Str -> Str;
    phase,
    \* each delivering thread's change, 0 for none
    \* @type: Str -> Int;
    cur,
    \* each delivering thread's listeners, taken with its change
    \* @type: Str -> Set(Str);
    snap,
    \* the listeners each delivering thread has called with its change
    \* @type: Str -> Set(Str);
    called,
    \* the history variable: the numbers of the changes in the order they were announced
    \* @type: Seq(Int);
    announcements,
    \* the history variable: the changes whose delivery ended
    \* @type: Set(Int);
    done,
    \* the history variable: each listener's registration point, the number of changes
    \* announced when its history was read, or -1 before
    \* @type: Str -> Int;
    from,
    \* the history variable: what each listener was handed, in order
    \* @type: Str -> Seq(Int);
    received

vars == <<made, slots, told, table, holder, phase, cur, snap, called, announcements, done, from,
          received>>

\* What a listener may rely on, the history variables read as the promise's.
Svc == INSTANCE ConnEventsService WITH announced <- Len(announcements)
Kinds == Svc!Kinds

\* The slot a change of kind k is written to: its own, or, with one slot a place, that one.
\* @type: (Str) => Str;
SlotOf(k) == IF TwoSlots THEN k ELSE "attach"

\* @type: Set(Str);
Delivering == {t \in Threads : phase[t] = "deliver"}

\* The changes being delivered.
\* @type: Set(Int);
InFlight == {cur[t] : t \in Delivering}

\* The changes the slots sl hold that no deliverer in busy has taken.
\* @type: (Str -> (Str -> Int), Set(Int)) => Set(Int);
TakeableOf(sl, busy) == {sl[p][k] : p \in Places, k \in Kinds} \ ({0} \cup busy)

\* The changes of S a deliverer may take: the least, or without the part any.
\* @type: (Set(Int)) => Set(Int);
Choices(S) == IF SeqOrder THEN {s \in S : \A u \in S : s <= u} ELSE S

\* The listeners thread t has still to call with its change.
\* @type: (Str) => Set(Str);
Callable(t) == (IF SnapshotAtTake THEN snap[t] ELSE table) \ called[t]

\* The history a listener is handed: an attach for each place whose already announced
\* change is an attach, in number order.
\* @type: Seq(Int);
Replay == Svc!BySeq({i \in {told[p] : p \in Places} : i # 0 /\ made[i].kind = "attach"})

Init ==
    /\ made = <<>>
    /\ slots = [p \in Places |-> [k \in Kinds |-> 0]]
    /\ told = [p \in Places |-> 0]
    /\ table = {}
    /\ holder = {}
    /\ phase = [t \in Threads |-> "idle"]
    /\ cur = [t \in Threads |-> 0]
    /\ snap = [t \in Threads |-> {}]
    /\ called = [t \in Threads |-> {}]
    /\ announcements = <<>>
    /\ done = {}
    /\ from = [l \in Listeners |-> -1]
    /\ received = [l \in Listeners |-> <<>>]

\* Thread t, inside the lock, takes the change s to deliver: it announces it, makes it its
\* place's already announced change, and takes the listeners in the table. It lets the lock
\* go, or, without CallOutsideLock, holds it until it stops delivering.
\* @type: (Str, Int) => Bool;
TakeFor(t, s) ==
    /\ phase' = [phase EXCEPT ![t] = "deliver"]
    /\ cur' = [cur EXCEPT ![t] = s]
    /\ snap' = [snap EXCEPT ![t] = table]
    /\ called' = [called EXCEPT ![t] = {}]
    /\ announcements' = Append(announcements, s)
    /\ told' = [told EXCEPT ![made[s].place] = s]
    /\ holder' = IF CallOutsideLock THEN {} ELSE {t}

\* Thread t runs an engine step inside the lock, which changes the face at place p and
\* reports it: the change takes the next number and is written into its slot, over what the
\* slot holds. A detached place is attached again only once its detach is delivered.
\* @type: (Str, Str) => Bool;
Step(t, p) ==
    LET k == IF Svc!Up(p) THEN "detach" ELSE "attach"
        s == Len(made) + 1
    IN
    /\ phase[t] = "idle"
    /\ holder = {}
    /\ Len(made) < MaxChanges
    /\ (k = "attach" /\ HoldUntilDelivered) => slots[p][SlotOf("detach")] = 0
    /\ made' = Append(made, [place |-> p, kind |-> k])
    /\ slots' = [slots EXCEPT ![p][SlotOf(k)] = s]
    /\ phase' = [phase EXCEPT ![t] = "attempt"]
    /\ UNCHANGED <<told, table, holder, cur, snap, called, announcements, done, from, received>>

\* Thread t, after its engine step, tries to deliver inside the lock: it takes a change if
\* the slots hold one and no other thread delivers, and goes back to idle otherwise.
\* @type: (Str) => Bool;
Attempt(t) ==
    LET free == TakeableOf(slots, InFlight) IN
    /\ phase[t] = "attempt"
    /\ holder = {}
    /\ IF (OneDeliverer => Delivering = {}) /\ free # {}
         THEN \E s \in Choices(free) : TakeFor(t, s)
         ELSE /\ phase' = [phase EXCEPT ![t] = "idle"]
              /\ UNCHANGED <<cur, snap, called, announcements, told, holder>>
    /\ UNCHANGED <<made, slots, table, done, from, received>>

\* Thread t calls listener l with its change. The callback may read the faces, which takes
\* the session lock, so it runs to its end only when no thread holds the lock across steps.
\* @type: (Str, Str) => Bool;
Call(t, l) ==
    /\ phase[t] = "deliver"
    /\ l \in Callable(t)
    /\ holder = {}
    /\ received' = [received EXCEPT ![l] = Append(@, cur[t])]
    /\ called' = [called EXCEPT ![t] = @ \cup {l}]
    /\ UNCHANGED <<made, slots, told, table, holder, phase, cur, snap, announcements, done, from>>

\* Thread t has called every listener with its change: inside the lock it frees the change's
\* slot, and takes the next change if the slots hold one, or stops delivering.
\* @type: (Str) => Bool;
Finish(t) ==
    LET s == cur[t]
        p == made[s].place
        sl == [slots EXCEPT ![p] = [k \in Kinds |-> IF slots[p][k] = s THEN 0 ELSE slots[p][k]]]
        free == TakeableOf(sl, InFlight \ {s})
    IN
    /\ phase[t] = "deliver"
    /\ Callable(t) = {}
    /\ holder \subseteq {t}
    /\ slots' = sl
    /\ done' = done \cup {s}
    /\ IF DrainBeforeLeave /\ free # {} /\ (OneDeliverer => Delivering = {t})
         THEN \E n \in Choices(free) : TakeFor(t, n)
         ELSE /\ phase' = [phase EXCEPT ![t] = "idle"]
              /\ cur' = [cur EXCEPT ![t] = 0]
              /\ snap' = [snap EXCEPT ![t] = {}]
              /\ called' = [called EXCEPT ![t] = {}]
              /\ holder' = {}
              /\ UNCHANGED <<announcements, told>>
    /\ UNCHANGED <<made, table, from, received>>

\* The history of listener l read and handed to it: its registration point.
\* @type: (Str) => Bool;
ReadHistory(l) ==
    /\ from' = [from EXCEPT ![l] = Len(announcements)]
    /\ received' = [received EXCEPT ![l] = @ \o Replay]

\* Listener l registers inside the lock: its history read and handed to it, and it is put in
\* the table, both before the lock is let go. Without InsertInLock it is put in the table
\* after (Complete); without ReplayInLock its history is read after (Complete).
\* @type: (Str) => Bool;
Register(l) ==
    /\ from[l] = -1
    /\ l \notin table
    /\ holder = {}
    /\ IF ReplayInLock /\ InsertInLock
         THEN /\ ReadHistory(l)
              /\ table' = table \cup {l}
         ELSE IF ReplayInLock
         THEN /\ ReadHistory(l)
              /\ UNCHANGED table
         ELSE /\ table' = table \cup {l}
              /\ UNCHANGED <<from, received>>
    /\ UNCHANGED <<made, slots, told, holder, phase, cur, snap, called, announcements, done>>

\* The second half of a registration a part's absence splits: the listener put in the table
\* in a lock of its own, or its history read with no lock.
\* @type: (Str) => Bool;
Complete(l) ==
    /\ ~(ReplayInLock /\ InsertInLock)
    /\ IF ReplayInLock
         THEN /\ from[l] >= 0
              /\ l \notin table
              /\ holder = {}
              /\ table' = table \cup {l}
              /\ UNCHANGED <<from, received>>
         ELSE /\ l \in table
              /\ from[l] = -1
              /\ ReadHistory(l)
              /\ UNCHANGED table
    /\ UNCHANGED <<made, slots, told, holder, phase, cur, snap, called, announcements, done>>

\* What thread t does to deliver, which it is not kept from for good.
\* @type: (Str) => Bool;
Deliver(t) == Attempt(t) \/ Finish(t) \/ \E l \in Listeners : Call(t, l)

Next ==
    \/ \E t \in Threads, p \in Places : Step(t, p)
    \/ \E t \in Threads : Deliver(t)
    \/ \E l \in Listeners : Register(l) \/ Complete(l)

Spec == Init /\ [][Next]_vars

\* A thread that delivers is not starved: it tries, calls and ends. No engine step and no
\* registration is asked to happen.
LiveSpec == Spec /\ \A t \in Threads : WF_vars(Deliver(t))

-----------------------------------------------------------------------------
\* Every attach and detach is handed to each listener once, in its place's order, its
\* history included (the promise's sentences, read of the history variables).
InOrder == Svc!InOrder
AtMostOnce == Svc!AtMostOnce

\* No place holds more than two changes whose delivery has not ended: what its two slots hold.
SlotBound ==
    \A p \in Places :
        Cardinality({i \in 1..MaxChanges : i <= Len(made) /\ made[i].place = p /\ i \notin done}) <= 2

\* The refinement mapping reads the promise's announced as a count, the changes numbered 1 to
\* Len(announcements). That is the set announced when changes are announced in the order of their
\* numbers, none before it is made; a listener registered at a point among them and is handed only
\* changes announced. What a state can say of the refinement; that each step is one of the
\* promise's is said of steps, and TLC checks it (Refines).
\* @type: Bool;
AnnouncedByNumber ==
    /\ Len(announcements) <= Len(made)
    /\ \A i \in DOMAIN announcements : announcements[i] = i
    /\ \A l \in Listeners :
           /\ from[l] <= Len(announcements)
           /\ \A k \in DOMAIN received[l] : received[l][k] <= Len(announcements)

\* @type: (Str, Int) => Bool;
Got(l, i) == \E k \in DOMAIN received[l] : received[l][k] = i

\* Every change a listener is owed is handed to it in the end.
Delivered ==
    \A l \in Listeners : \A i \in 1..MaxChanges :
        (from[l] >= 0 /\ i \in Svc!OwedSet(l)) ~> Got(l, i)

\* Nothing is left to deliver: no slot holds a change and no thread delivers. It must stay
\* possible from every state (AG EF Quiet, docs/adr/0115, D9).
Quiet ==
    /\ \A p \in Places, k \in Kinds : slots[p][k] = 0
    /\ Delivering = {}

Refines == Svc!Spec
-----------------------------------------------------------------------------
\* SlotBound, InOrder, AtMostOnce and AnnouncedByNumber for every length of execution (docs/adr/0115,
\* D3 of SCE): an inductive invariant that implies the four, checked by Apalache at the parameters
\* of a configuration (models.json), over every state it allows and not only the reachable ones.
\*
\* Why: the slots hold the changes whose delivery has not ended, each in its place's slot of its
\* kind, and those are the last changes made: every change announced has ended but the one being
\* delivered. So the least a slot holds is the next number to announce, the deliverer announces the
\* changes in the order of their numbers (SeqOrder), and the change it delivers is the last one
\* announced, there being one deliverer (OneDeliverer). No change is written over: a detach not
\* delivered is the last change of its place, so the next change there is an attach, which waits
\* for it (HoldUntilDelivered), and an attach not delivered is followed at its place by a detach
\* alone, which has a slot of its own (TwoSlots). The already announced change of a place is its
\* last change announced, so the history a listener is handed is the promise's. A listener in the
\* table has registered among the announced changes (ReplayInLock, InsertInLock), and a deliverer
\* calls the listeners registered before its change was announced (SnapshotAtTake). So what a
\* listener was handed is its history, then the changes announced after it registered, in the
\* order of their numbers, up to the last one delivered to it: a prefix of what it is owed, with
\* nothing twice.

\* Whether the last change of place p is an attach.
\* @type: (Str) => Bool;
LastIsAttach(p) ==
    \E i \in DOMAIN made :
        /\ made[i].place = p
        /\ made[i].kind = "attach"
        /\ \A j \in DOMAIN made : j > i => made[j].place # p

\* The changes whose delivery has ended: every one announced but the one a thread delivers.
\* @type: Set(Int);
Ended == {i \in 1..MaxChanges : i <= Len(announcements) /\ \A t \in Threads : cur[t] # i}

\* The changes announced after listener l registered that it was handed: each whose delivery has
\* ended, and the one being delivered once l is called with it.
\* @type: (Str) => Set(Int);
DeliveredTo(l) ==
    {i \in 1..MaxChanges :
        /\ from[l] < i
        /\ i <= Len(announcements)
        /\ \/ i \in done
           \/ \E t \in Threads : cur[t] = i /\ l \in called[t]}

\* What listener l was handed: its history, then the changes delivered to it after.
\* @type: (Str) => Set(Int);
Handed(l) == Svc!ReplayOf(from[l]) \cup DeliveredTo(l)

\* Each variable a value of its type, for Apalache to start the step and the implication from,
\* conjoined with the invariant (the types of models.json): a sequence is given one only by Gen.
\* The invariant implies that every sequence is at most MaxChanges long and every other value is
\* in the set given here, so this narrows nothing the invariant does not.
\* @type: Bool;
TypeOK ==
    /\ made = Gen(MaxChanges)
    /\ slots \in [Places -> [Kinds -> 0..MaxChanges]]
    /\ told \in [Places -> 0..MaxChanges]
    /\ table \in SUBSET Listeners
    /\ holder \in SUBSET Threads
    /\ phase \in [Threads -> {"idle", "attempt", "deliver"}]
    /\ cur \in [Threads -> 0..MaxChanges]
    /\ snap \in [Threads -> SUBSET Listeners]
    /\ called \in [Threads -> SUBSET Listeners]
    /\ announcements = Gen(MaxChanges)
    /\ done \in SUBSET (1..MaxChanges)
    /\ from \in [Listeners -> (-1)..MaxChanges]
    /\ received = [l \in Listeners |-> Gen(MaxChanges)]

\* @type: Bool;
IndInv ==
    \* The values the steps keep in their sets.
    /\ Len(made) <= MaxChanges
    /\ \A i \in DOMAIN made : made[i].place \in Places /\ made[i].kind \in Kinds
    /\ slots \in [Places -> [Kinds -> 0..MaxChanges]]
    /\ told \in [Places -> 0..MaxChanges]
    /\ table \subseteq Listeners
    /\ holder \subseteq Threads
    /\ phase \in [Threads -> {"idle", "attempt", "deliver"}]
    /\ cur \in [Threads -> 0..MaxChanges]
    /\ snap \in [Threads -> SUBSET Listeners]
    /\ called \in [Threads -> SUBSET Listeners]
    /\ from \in [Listeners -> (-1)..MaxChanges]
    \* Changes are announced in the order of their numbers, none before it is made.
    /\ Len(announcements) <= Len(made)
    /\ \A i \in DOMAIN announcements : announcements[i] = i
    \* At most one thread delivers, and its change is the last one announced; a thread that does
    \* not deliver holds no change and no listeners.
    /\ \A t, u \in Threads : (phase[t] = "deliver" /\ phase[u] = "deliver") => t = u
    /\ \A t \in Threads :
           IF phase[t] = "deliver"
             THEN cur[t] = Len(announcements) /\ cur[t] >= 1
             ELSE cur[t] = 0 /\ snap[t] = {} /\ called[t] = {}
    \* Every change announced has ended its delivery but the one being delivered.
    /\ done = Ended
    \* The slots hold the changes whose delivery has not ended, each in its place's slot of its
    \* kind, and nothing else.
    /\ \A p \in Places, k \in Kinds :
           slots[p][k] # 0 =>
               /\ slots[p][k] <= Len(made)
               /\ made[slots[p][k]].place = p
               /\ made[slots[p][k]].kind = k
               /\ slots[p][k] \notin done
    /\ \A i \in DOMAIN made : i \notin done => slots[made[i].place][made[i].kind] = i
    \* A face is attached where the last change of its place is an attach, and a detach not
    \* delivered is the last change of its place.
    /\ \A p \in Places : Svc!Up(p) <=> LastIsAttach(p)
    /\ \A p \in Places :
           slots[p]["detach"] # 0 =>
               \A j \in DOMAIN made : j > slots[p]["detach"] => made[j].place # p
    \* The already announced change of each place is its last change announced, 0 for none.
    /\ \A p \in Places :
           /\ told[p] <= Len(announcements)
           /\ told[p] # 0 => made[told[p]].place = p
           /\ \A j \in DOMAIN announcements : j > told[p] => made[j].place # p
    \* A listener is in the table once it has registered, at a point among the announced changes,
    \* and the listeners a deliverer calls are those registered before its change was announced.
    /\ \A l \in Listeners : (l \in table <=> from[l] >= 0) /\ from[l] <= Len(announcements)
    /\ \A t \in Threads :
           /\ called[t] \subseteq snap[t]
           /\ phase[t] = "deliver" =>
                  snap[t] = {l \in Listeners : 0 <= from[l] /\ from[l] < cur[t]}
    \* What each listener was handed: nothing before it registered, then its history and the
    \* changes delivered to it after, in the order of their numbers.
    /\ \A l \in Listeners :
           IF from[l] < 0 THEN received[l] = <<>> ELSE received[l] = Svc!BySeq(Handed(l))
====
