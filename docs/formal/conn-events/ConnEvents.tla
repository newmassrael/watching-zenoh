---- MODULE ConnEvents ----
(***************************************************************************)
(* The connection events of a pico C ABI session, the mechanism of SCE     *)
(* docs/adr/0115 D2 as watching-zenoh's engine has it after DEC2           *)
(* (docs/c-abi-migration/conn-events-model.md, sections 3 and 4), refining *)
(* ConnEventsService.                                                      *)
(*                                                                         *)
(* An engine step changes the faces inside the session lock and reports    *)
(* each change there: it numbers it with the next of one monotone sequence *)
(* and writes the number into its place's slot of that kind, each place    *)
(* having two slots, one for an attach and one for a detach. A step may    *)
(* report several changes at several places (a group's end, a round of     *)
(* tasks), each one a change here, made while the stepping thread holds    *)
(* the lock (holder), so that no other thread acts between them. The       *)
(* places are a pool (Pool, the accepted links' max_faces places, which    *)
(* also stands for a group's member rows) and the dial role's own place    *)
(* (DialPlace). An arrival to the pool takes a free place or is refused    *)
(* in the step it comes; the dial role waits for its own place.            *)
(*                                                                         *)
(* A change is set "owed" when it is reported. A thread that ran a step    *)
(* then tries the hand-out: if no thread holds it, it takes the change of  *)
(* the least number the slots hold, which empties its slot; it calls each  *)
(* listener in the table whose registration point is below the change      *)
(* (since), a call being two steps, its pick and its return; then it takes *)
(* the next change. A take that finds nothing clears owed; one that finds  *)
(* a history under way takes nothing (paused). Either way the thread lets  *)
(* go of the hand-out and then looks at owed again, claiming it anew if    *)
(* set.                                                                    *)
(*                                                                         *)
(* A listener registers in one span of the lock: its since is the stamp of *)
(* the last change taken, it is put in the table, and a history is counted *)
(* under way, which pauses the take. Its history is then walked a place at *)
(* a time, each place read under the lock (its announced state, from what  *)
(* its slots hold and whether a face stands) and called with no lock held; *)
(* at the end the history is counted done and the thread tries the         *)
(* hand-out. A listener is undeclared by taking it out of the table and    *)
(* waiting for a call of it under way on another thread; from its own      *)
(* call, an undeclare retires the call and returns. A close tells nothing, *)
(* drops what is held untold, and ends every listener.                     *)
(*                                                                         *)
(* The parts, each a constant that is TRUE in the protocol, and each taken *)
(* out by a run that must find what it breaks:                             *)
(*   TwoSlots            a place has a slot for its attach and one for its *)
(*                       detach; without it one slot, written over         *)
(*   HoldUntilTaken      an attach is not admitted at a place whose detach *)
(*                       slot holds a change not taken                     *)
(*   SeqOrder            a take takes the change of the least number       *)
(*   OneDeliverer        one thread holds the hand-out at a time           *)
(*   LookAfterRelease    a thread that lets go of the hand-out looks at    *)
(*                       owed again                                        *)
(*   CallOutsideLock     a listener and a history are called with the lock *)
(*                       let go                                            *)
(*   PauseForHistory     no change is taken while a history is under way   *)
(*   SinceFilter         a change goes only to listeners whose since is    *)
(*                       below its number                                  *)
(*   RegisterInOneSpan   since, the insert and the pause in one span; with-*)
(*                       out it the insert and the pause come after        *)
(*   HistoryOfAnnounced  a place's history is its announced state; without *)
(*                       it, whether a face stands now                     *)
(*   CountApart          a refusal is recorded by its cause                *)
(*   WaitForCall         an undeclare waits for a call of its listener on  *)
(*                       another thread                                    *)
(*   RetireOwnCall       an undeclare from the listener's own call retires *)
(*                       it and returns                                    *)
(*                                                                         *)
(* made, announcements, done, told, from, received, kept, last and         *)
(* lastRefusal are history variables, read by the properties and the proof *)
(* alone; no runtime keeps them as they are here.                          *)
(*                                                                         *)
(* Taken as given, for watching-zenoh to show of its engine:               *)
(*   - an engine step, a take, the end of a delivery, a registration's     *)
(*     span and each place of a history are each one atomic step;          *)
(*   - a delivery is tried by the thread that ran an engine step, after    *)
(*     the step, and by a thread that ended a history;                     *)
(*   - a listener's callback and a history callback return, and may read   *)
(*     the faces (z_info_transports, z_info_links), which takes the lock;  *)
(*   - a close happens only while no call and no history is under way.     *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets, Apalache

CONSTANTS
    \* the pool of places an accepted link or a group member takes
    \* @type: Set(Str);
    Pool,
    \* the dial role's own place, which no other face takes
    \* @type: Str;
    DialPlace,
    \* the listeners that may register
    \* @type: Set(Str);
    Listeners,
    \* the threads that run engine steps, deliver and register
    \* @type: Set(Str);
    Threads,
    \* the most changes the engine reports
    \* @type: Int;
    MaxChanges,
    \* whether the session may be closed: a parameter of the run, not a part
    \* @type: Bool;
    Closes,
    \* whether a change that leaves the dial role's place without a face keeps one change of the
    \* bound for the role's return: a parameter of the run, not a part, on in the runs that
    \* check DialReturns and off in the rest
    \* @type: Bool;
    DialReserve,
    \* the parts
    \* @type: Bool;
    TwoSlots,
    \* @type: Bool;
    HoldUntilTaken,
    \* @type: Bool;
    SeqOrder,
    \* @type: Bool;
    OneDeliverer,
    \* @type: Bool;
    LookAfterRelease,
    \* @type: Bool;
    CallOutsideLock,
    \* @type: Bool;
    PauseForHistory,
    \* @type: Bool;
    SinceFilter,
    \* @type: Bool;
    RegisterInOneSpan,
    \* @type: Bool;
    HistoryOfAnnounced,
    \* @type: Bool;
    CountApart,
    \* @type: Bool;
    WaitForCall,
    \* @type: Bool;
    RetireOwnCall

ASSUME DialPlace \notin Pool

VARIABLES
    \* the history variable: every change reported, in the order of its number
    \* @type: Seq({place: Str, kind: Str});
    made,
    \* each place's two slots, by kind: the number of the change it holds not yet taken, 0 for none
    \* @type: Str -> (Str -> Int);
    slots,
    \* the history variable: each place's last change taken, 0 for none; the code keeps no such
    \* mark, and only the proof reads it
    \* @type: Str -> Int;
    told,
    \* the listeners in the table
    \* @type: Set(Str);
    table,
    \* the thread that holds the session lock across steps: one in the middle of an engine step
    \* that reports several changes, or a deliverer or a registration without CallOutsideLock
    \* @type: Set(Str);
    holder,
    \* each thread: idle; step (in an engine step); attempt (about to try the hand-out); deliver
    \* (holds the hand-out with a change); leaving (holds it, its take found nothing or paused);
    \* look (let go of it, about to look at owed)
    \* @type: Str -> Str;
    phase,
    \* each delivering thread's change, 0 for none
    \* @type: Str -> Int;
    cur,
    \* the listeners each delivering thread's call has returned from with its change
    \* @type: Str -> Set(Str);
    called,
    \* the listener each thread is calling, "" for none: picked, and not returned
    \* @type: Str -> Str;
    calling,
    \* whether each thread's call is one its listener undeclared itself from
    \* @type: Str -> Bool;
    own,
    \* the history variable: the numbers of the changes in the order they were taken
    \* @type: Seq(Int);
    announcements,
    \* the history variable: the changes whose delivery ended
    \* @type: Set(Int);
    done,
    \* whether a change was reported that no take has found nothing after
    \* @type: Bool;
    owed,
    \* the stamp of the last change taken, 0 for none
    \* @type: Int;
    lastTaken,
    \* each listener's since: the stamp of the last change taken at its registration, -1 before
    \* @type: Str -> Int;
    since,
    \* the listeners whose history is under way; the code counts them
    \* @type: Set(Str);
    histories,
    \* the listener each thread is registering, "" for none
    \* @type: Str -> Str;
    regOf,
    \* the history variable: each listener's registration point, the number of changes taken
    \* at it, or -1 before
    \* @type: Str -> Int;
    from,
    \* the history variable: what each listener was handed, in order
    \* @type: Str -> Seq(Int);
    received,
    \* the places whose history each listener has still to be handed
    \* @type: Str -> Set(Str);
    pending,
    \* each listener's undeclare: none, out (taken out of the table, not returned), or done
    \* @type: Str -> Str;
    undecl,
    \* the history variable: the length of what each listener held when its undeclare returned,
    \* or -1
    \* @type: Str -> Int;
    kept,
    \* the history variable: the number of the last change the hand-out handed each listener,
    \* its since if none, -1 before it registered
    \* @type: Str -> Int;
    last,
    \* the history variable: the last refusal of an arrival to the pool, its cause and the
    \* pool's free and held places at it
    \* @type: {cause: Str, free: Set(Str), held: Set(Str)};
    lastRefusal,
    \* whether the session is closed
    \* @type: Bool;
    closed

vars == <<made, slots, told, table, holder, phase, cur, called, calling, own, announcements, done,
          owed, lastTaken, since, histories, regOf, from, received, pending, undecl, kept, last,
          lastRefusal, closed>>

\* @type: Set(Str);
Places == Pool \cup {DialPlace}

\* What a listener may rely on, the history variables read as the promise's: the promise's
\* history walk is the protocol's.
Svc == INSTANCE ConnEventsService
    WITH Places <- Places, announced <- Len(announcements), walking <- pending
Kinds == Svc!Kinds

\* @type: Set(Str);
Phases == {"idle", "step", "attempt", "deliver", "leaving", "look"}

\* @type: Set({cause: Str, free: Set(Str), held: Set(Str)});
Refusals == [cause : {"none", "full", "held"}, free : SUBSET Pool, held : SUBSET Pool]

\* The slot a change of kind k is written to: its own, or, with one slot a place, that one.
\* @type: (Str) => Str;
SlotOf(k) == IF TwoSlots THEN k ELSE "attach"

\* The threads that hold the hand-out.
\* @type: Set(Str);
Holders == {t \in Threads : phase[t] \in {"deliver", "leaving"}}

\* The changes the slots hold: reported and not taken.
\* @type: Set(Int);
Takeable == {slots[p][k] : p \in Places, k \in Kinds} \ {0}

\* The changes of S a take may take: the least, or without the part any.
\* @type: (Set(Int)) => Set(Int);
Choices(S) == IF SeqOrder THEN {s \in S : \A u \in S : s <= u} ELSE S

\* The listeners thread t has still to call with its change: those in the table whose since is
\* below it, or without the part all of the table.
\* @type: (Str) => Set(Str);
Callable(t) == {l \in Listeners : l \in table /\ (SinceFilter => since[l] < cur[t])} \ called[t]

\* The last change of place p numbered below x, as a set of none or one.
\* @type: (Str, Int) => Set(Int);
Before(p, x) ==
    {i \in 1..MaxChanges :
        /\ i < x
        /\ i <= Len(made)
        /\ made[i].place = p
        /\ \A j \in 1..MaxChanges : (i < j /\ j < x /\ j <= Len(made)) => made[j].place # p}

\* The announced state of place p, read from what its slots hold and whether a face stands
\* (conn-events-model.md, section 3.1): the attach of the face announced as standing, as a set
\* of none or one. A detach not taken, alone or before an attach not taken: standing, as the face
\* the detach is of. An attach not taken, alone or before a detach not taken: absent. Nothing
\* held: standing as the face that stands, absent if none.
\* @type: (Str) => Set(Int);
AnnouncedRow(p) ==
    IF slots[p]["detach"] # 0 /\ (slots[p]["attach"] = 0 \/ slots[p]["detach"] < slots[p]["attach"])
      THEN Before(p, slots[p]["detach"])
      ELSE IF slots[p]["detach"] = 0 /\ slots[p]["attach"] = 0 /\ Svc!Up(p)
             THEN Before(p, MaxChanges + 1)
             ELSE {}

\* Whether a face stands at p now, from the changes made: what the history reads without the part.
\* @type: (Str) => Set(Int);
MadeRow(p) == IF Svc!Up(p) THEN Before(p, MaxChanges + 1) ELSE {}

\* @type: (Str) => Set(Int);
HistoryRow(p) == IF HistoryOfAnnounced THEN AnnouncedRow(p) ELSE MadeRow(p)

\* The pool's free places (no face, no detach not taken) and its places held by a detach not taken.
\* @type: Set(Str);
FreePlaces == {q \in Pool : ~Svc!Up(q) /\ slots[q]["detach"] = 0}
\* @type: Set(Str);
HeldPlaces == {q \in Pool : slots[q]["detach"] # 0}

\* Whether an arrival is admitted at place q.
\* @type: (Str) => Bool;
Admits(q) == ~Svc!Up(q) /\ (HoldUntilTaken => slots[q]["detach"] = 0)

\* Whether a change of kind k at p fits in the bound. With DialReserve, a change that leaves the
\* dial role's place without a face keeps one more change of the bound for its return, so that
\* MaxChanges never stands between the dial role and its place, which DialReturns needs at the
\* bound; without it, every change fits while the bound has room, and the pool may take them all.
\* @type: (Str, Str) => Bool;
Fits(p, k) ==
    Len(made) + 1
        + (IF DialReserve /\ (IF p = DialPlace THEN k = "detach" ELSE ~Svc!Up(DialPlace))
             THEN 1 ELSE 0)
        <= MaxChanges

Init ==
    /\ made = <<>>
    /\ slots = [p \in Places |-> [k \in Kinds |-> 0]]
    /\ told = [p \in Places |-> 0]
    /\ table = {}
    /\ holder = {}
    /\ phase = [t \in Threads |-> "idle"]
    /\ cur = [t \in Threads |-> 0]
    /\ called = [t \in Threads |-> {}]
    /\ calling = [t \in Threads |-> ""]
    /\ own = [t \in Threads |-> FALSE]
    /\ announcements = <<>>
    /\ done = {}
    /\ owed = FALSE
    /\ lastTaken = 0
    /\ since = [l \in Listeners |-> -1]
    /\ histories = {}
    /\ regOf = [t \in Threads |-> ""]
    /\ from = [l \in Listeners |-> -1]
    /\ received = [l \in Listeners |-> <<>>]
    /\ pending = [l \in Listeners |-> {}]
    /\ undecl = [l \in Listeners |-> "none"]
    /\ kept = [l \in Listeners |-> -1]
    /\ last = [l \in Listeners |-> -1]
    /\ lastRefusal = [cause |-> "none", free |-> {}, held |-> {}]
    /\ closed = FALSE

-----------------------------------------------------------------------------
\* Engine steps. A step reports its changes one at a time while its thread holds the lock, and
\* ends (StepEnd); no other thread acts in between, so the changes are one atomic step.

\* Whether thread t may report a change: the session open, t idle or in its own step.
\* @type: (Str) => Bool;
StepOpen(t) ==
    /\ ~closed
    /\ phase[t] \in {"idle", "step"}
    /\ regOf[t] = ""
    /\ holder \subseteq {t}

\* Thread t reports a change of kind k at place p: it takes the next number and is written into
\* its slot, over what the slot holds, and owed is set.
\* @type: (Str, Str, Str) => Bool;
MakeChange(t, p, k) ==
    /\ made' = Append(made, [place |-> p, kind |-> k])
    /\ slots' = [slots EXCEPT ![p][SlotOf(k)] = Len(made) + 1]
    /\ owed' = TRUE
    /\ phase' = [phase EXCEPT ![t] = "step"]
    /\ holder' = {t}

\* The face at place p is lost.
\* @type: (Str, Str) => Bool;
Lose(t, p) ==
    /\ StepOpen(t)
    /\ Svc!Up(p)
    /\ Fits(p, "detach")
    /\ MakeChange(t, p, "detach")
    /\ UNCHANGED <<lastRefusal, told, cur, called, announcements, done, lastTaken, calling, own,
                   table, since, histories, regOf, from, received, pending, undecl, kept, last,
                   closed>>

\* The dial role's face comes back to its own place, once the place is free.
\* @type: (Str) => Bool;
Redial(t) ==
    /\ StepOpen(t)
    /\ Admits(DialPlace)
    /\ Fits(DialPlace, "attach")
    /\ MakeChange(t, DialPlace, "attach")
    /\ UNCHANGED <<lastRefusal, told, cur, called, announcements, done, lastTaken, calling, own,
                   table, since, histories, regOf, from, received, pending, undecl, kept, last,
                   closed>>

\* An arrival to the pool, refused: no place, slot, table or listener changes and nothing is
\* owed, so the thread neither holds the lock for it nor tries the hand-out after it; only the
\* record of the last refusal is written, its cause and the pool's free and held places.
\* @type: Bool;
Refuse ==
    /\ lastRefusal' =
           [cause |-> IF CountApart /\ HeldPlaces = {} THEN "full" ELSE "held",
            free |-> FreePlaces,
            held |-> HeldPlaces]
    /\ UNCHANGED <<made, slots, owed, phase, holder>>

\* An arrival to the pool, answered in the step it comes: it takes a place the pool admits it
\* at, or, with none, is refused. It never waits.
\* @type: (Str) => Bool;
Arrive(t) ==
    /\ StepOpen(t)
    /\ IF \E q \in Pool : Admits(q)
         THEN /\ \E q \in Pool : Admits(q) /\ Fits(q, "attach") /\ MakeChange(t, q, "attach")
              /\ UNCHANGED lastRefusal
         ELSE Refuse
    /\ UNCHANGED <<told, cur, called, announcements, done, lastTaken, calling, own, table, since,
                   histories, regOf, from, received, pending, undecl, kept, last, closed>>

\* Thread t's step ends: it lets the lock go and tries the hand-out.
\* @type: (Str) => Bool;
StepEnd(t) ==
    /\ ~closed
    /\ phase[t] = "step"
    /\ phase' = [phase EXCEPT ![t] = "attempt"]
    /\ holder' = {}
    /\ UNCHANGED <<made, slots, owed, lastRefusal, told, cur, called, announcements, done,
                   lastTaken, calling, own, table, since, histories, regOf, from, received,
                   pending, undecl, kept, last, closed>>

-----------------------------------------------------------------------------
\* The hand-out.

\* Thread t takes the change s: it is announced, made its place's last change taken, and its
\* slot emptied. The thread lets the lock go, or, without CallOutsideLock, holds it until it
\* leaves.
\* @type: (Str, Int) => Bool;
TakeFor(t, s) ==
    /\ phase' = [phase EXCEPT ![t] = "deliver"]
    /\ cur' = [cur EXCEPT ![t] = s]
    /\ called' = [called EXCEPT ![t] = {}]
    /\ announcements' = Append(announcements, s)
    /\ told' = [told EXCEPT ![made[s].place] = s]
    /\ lastTaken' = s
    /\ slots' = [slots EXCEPT ![made[s].place] =
                    [k \in Kinds |->
                        IF slots[made[s].place][k] = s THEN 0 ELSE slots[made[s].place][k]]]
    /\ holder' = IF CallOutsideLock THEN {} ELSE {t}

\* Thread t's take found nothing or was paused: it holds the hand-out with no change, and lets
\* it go next (Release).
\* @type: (Str) => Bool;
Leave(t) ==
    /\ phase' = [phase EXCEPT ![t] = "leaving"]
    /\ cur' = [cur EXCEPT ![t] = 0]
    /\ called' = [called EXCEPT ![t] = {}]
    /\ holder' = {}
    /\ UNCHANGED <<announcements, told, lastTaken, slots>>

\* Thread t tries the hand-out: it goes idle if another thread holds it; it claims it otherwise
\* and takes: nothing while a history is under way (paused), the change of the least number,
\* or nothing found, which clears owed.
\* @type: (Str) => Bool;
Attempt(t) ==
    /\ phase[t] = "attempt"
    /\ holder = {}
    /\ ~closed
    /\ IF OneDeliverer /\ Holders \ {t} # {}
         THEN /\ phase' = [phase EXCEPT ![t] = "idle"]
              /\ UNCHANGED <<cur, called, announcements, told, lastTaken, slots, holder, owed>>
         ELSE IF PauseForHistory /\ histories # {}
                THEN Leave(t) /\ UNCHANGED owed
                ELSE IF Takeable # {}
                       THEN (\E s \in Choices(Takeable) : TakeFor(t, s)) /\ UNCHANGED owed
                       ELSE Leave(t) /\ owed' = FALSE
    /\ UNCHANGED <<made, lastRefusal, done, calling, own, table, since, histories, regOf, from,
                   received, pending, undecl, kept, last, closed>>

\* Thread t, with no call under way, has called every listener it is to call with its change:
\* the delivery ends, and it takes again.
\* @type: (Str) => Bool;
Finish(t) ==
    /\ phase[t] = "deliver"
    /\ calling[t] = ""
    /\ regOf[t] = ""
    /\ Callable(t) = {}
    /\ holder \subseteq {t}
    /\ ~closed
    /\ done' = done \cup {cur[t]}
    /\ IF PauseForHistory /\ histories # {}
         THEN Leave(t) /\ UNCHANGED owed
         ELSE IF Takeable # {} /\ (OneDeliverer => Holders = {t})
                THEN (\E n \in Choices(Takeable) : TakeFor(t, n)) /\ UNCHANGED owed
                ELSE Leave(t) /\ owed' = (Takeable # {} /\ owed)
    /\ UNCHANGED <<made, lastRefusal, calling, own, table, since, histories, regOf, from,
                   received, pending, undecl, kept, last, closed>>

\* Thread t lets go of the hand-out, and looks at owed again next, or without the part goes idle.
\* @type: (Str) => Bool;
Release(t) ==
    /\ phase[t] = "leaving"
    /\ holder = {}
    /\ ~closed
    /\ phase' = [phase EXCEPT ![t] = IF LookAfterRelease THEN "look" ELSE "idle"]
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, told, cur, called, announcements,
                   done, lastTaken, calling, own, table, since, histories, regOf, from, received,
                   pending, undecl, kept, last, closed>>

\* Thread t looks at owed after letting go: set, it tries the hand-out again.
\* @type: (Str) => Bool;
Recheck(t) ==
    /\ phase[t] = "look"
    /\ holder = {}
    /\ ~closed
    /\ phase' = [phase EXCEPT ![t] = IF owed THEN "attempt" ELSE "idle"]
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, told, cur, called, announcements,
                   done, lastTaken, calling, own, table, since, histories, regOf, from, received,
                   pending, undecl, kept, last, closed>>

\* Thread t picks listener l to call with its change. The callback may read the faces, which
\* takes the session lock, so it is called only when no thread holds the lock across steps.
\* @type: (Str, Str) => Bool;
Pick(t, l) ==
    /\ phase[t] = "deliver"
    /\ calling[t] = ""
    /\ regOf[t] = ""
    /\ l \in Callable(t)
    /\ holder = {}
    /\ ~closed
    /\ calling' = [calling EXCEPT ![t] = l]
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, phase, told, cur, called,
                   announcements, done, lastTaken, own, table, since, histories, regOf, from,
                   received, pending, undecl, kept, last, closed>>

\* Thread t's call returns: its listener is handed the change; a call its listener undeclared
\* itself from returns once that undeclare did, and drops the closure.
\* @type: (Str) => Bool;
Return(t) ==
    /\ calling[t] # ""
    /\ regOf[t] = ""
    /\ holder = {}
    /\ ~closed
    /\ called' = [called EXCEPT ![t] = @ \cup {calling[t]}]
    /\ calling' = [calling EXCEPT ![t] = ""]
    /\ IF own[t]
         THEN /\ undecl[calling[t]] = "done"
              /\ own' = [own EXCEPT ![t] = FALSE]
              /\ UNCHANGED <<received, last>>
         ELSE /\ received' = [received EXCEPT ![calling[t]] = Append(@, cur[t])]
              /\ last' = [last EXCEPT ![calling[t]] = cur[t]]
              /\ UNCHANGED own
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, phase, told, cur, announcements, done,
                   lastTaken, table, since, histories, regOf, from, pending, undecl, kept, closed>>

-----------------------------------------------------------------------------
\* Registration, in the one form DEC2 keeps.

\* Thread t, idle or inside a call, registers listener l: since is the stamp of the last change
\* taken, from the count taken; it is put in the table and its history counted under way, in
\* the same span, or without the part in a span after (RegisterInsert).
\* @type: (Str, Str) => Bool;
RegisterBegin(t, l) ==
    /\ ~closed
    /\ from[l] = -1
    /\ regOf[t] = ""
    /\ holder = {}
    /\ phase[t] = "idle" \/ (calling[t] # "" /\ ~own[t])
    /\ since' = [since EXCEPT ![l] = lastTaken]
    /\ from' = [from EXCEPT ![l] = Len(announcements)]
    /\ last' = [last EXCEPT ![l] = lastTaken]
    /\ pending' = [pending EXCEPT ![l] = Places]
    /\ regOf' = [regOf EXCEPT ![t] = l]
    /\ IF RegisterInOneSpan
         THEN table' = table \cup {l} /\ histories' = histories \cup {l}
         ELSE UNCHANGED <<table, histories>>
    /\ holder' = IF CallOutsideLock THEN {} ELSE {t}
    /\ UNCHANGED <<made, slots, owed, lastRefusal, phase, told, cur, called, announcements, done,
                   lastTaken, calling, own, received, undecl, kept, closed>>

\* Without RegisterInOneSpan, the second span: the listener put in the table and its history
\* counted under way.
\* @type: (Str, Str) => Bool;
RegisterInsert(t, l) ==
    /\ ~closed
    /\ regOf[t] = l
    /\ l \notin table
    /\ l \notin histories
    /\ holder = {}
    /\ table' = table \cup {l}
    /\ histories' = histories \cup {l}
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, phase, told, cur, called,
                   announcements, done, lastTaken, calling, own, since, regOf, from, received,
                   pending, undecl, kept, last, closed>>

\* Listener l is handed the history of place p: its announced state read under the lock, the
\* callback called with no lock held, so it may read the faces.
\* @type: (Str, Str, Str) => Bool;
HistoryCall(t, l, p) ==
    /\ ~closed
    /\ regOf[t] = l
    /\ l \in histories
    /\ p \in pending[l]
    /\ holder = {}
    /\ received' = [received EXCEPT ![l] = @ \o Svc!BySeq(HistoryRow(p))]
    /\ pending' = [pending EXCEPT ![l] = @ \ {p}]
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, phase, told, cur, called,
                   announcements, done, lastTaken, calling, own, table, since, histories, regOf,
                   from, undecl, kept, last, closed>>

\* Listener l's history has every place: the history is counted done, and the registering
\* thread, if it was idle, tries the hand-out; one inside a call goes back to it.
\* @type: (Str, Str) => Bool;
RegisterEnd(t, l) ==
    /\ ~closed
    /\ regOf[t] = l
    /\ l \in histories
    /\ pending[l] = {}
    /\ histories' = histories \ {l}
    /\ regOf' = [regOf EXCEPT ![t] = ""]
    /\ phase' = [phase EXCEPT ![t] = IF phase[t] = "idle" THEN "attempt" ELSE phase[t]]
    /\ holder' = IF CallOutsideLock THEN holder ELSE {}
    /\ UNCHANGED <<made, slots, owed, lastRefusal, told, cur, called, announcements, done,
                   lastTaken, calling, own, table, since, from, received, pending, undecl, kept,
                   last, closed>>

-----------------------------------------------------------------------------
\* Undeclare and close.

\* Listener l, whose registration returned, is taken out of the table.
\* @type: (Str) => Bool;
UndeclareBegin(l) ==
    /\ ~closed
    /\ l \in table
    /\ undecl[l] = "none"
    /\ \A t \in Threads : regOf[t] # l
    /\ table' = table \ {l}
    /\ undecl' = [undecl EXCEPT ![l] = "out"]
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, phase, told, cur, called,
                   announcements, done, lastTaken, calling, own, since, histories, regOf, from,
                   received, pending, kept, last, closed>>

\* Listener l's undeclare returns, once no other thread is calling it (WaitForCall); its own
\* call it is undeclared from, retired, is not waited for (RetireOwnCall).
\* @type: (Str) => Bool;
UndeclareEnd(l) ==
    /\ ~closed
    /\ undecl[l] = "out"
    /\ WaitForCall => \A t \in Threads : calling[t] = l => (RetireOwnCall /\ own[t])
    /\ undecl' = [undecl EXCEPT ![l] = "done"]
    /\ kept' = [kept EXCEPT ![l] = Len(received[l])]
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, phase, told, cur, called,
                   announcements, done, lastTaken, calling, own, table, since, histories, regOf,
                   from, received, pending, last, closed>>

\* Listener l's callback, called by thread t with its change, undeclares l: the change is
\* handed, l taken out of the table and the call marked as its own; the undeclare returns next
\* (UndeclareEnd), and the call after it.
\* @type: (Str, Str) => Bool;
CallAndUndeclare(t, l) ==
    /\ ~closed
    /\ calling[t] = l
    /\ ~own[t]
    /\ undecl[l] = "none"
    /\ regOf[t] = ""
    /\ holder = {}
    /\ received' = [received EXCEPT ![l] = Append(@, cur[t])]
    /\ last' = [last EXCEPT ![l] = cur[t]]
    /\ table' = table \ {l}
    /\ undecl' = [undecl EXCEPT ![l] = "out"]
    /\ own' = [own EXCEPT ![t] = TRUE]
    /\ UNCHANGED <<made, slots, owed, lastRefusal, holder, phase, told, cur, called,
                   announcements, done, lastTaken, calling, since, histories, regOf, from,
                   pending, kept, closed>>

\* The session is closed while no call and no history is under way: it tells nothing, drops
\* what is held untold, ends the hand-out, and every listener is gone with what it holds.
\* @type: Bool;
Close ==
    /\ Closes
    /\ ~closed
    /\ holder = {}
    /\ \A t \in Threads : calling[t] = "" /\ regOf[t] = ""
    /\ closed' = TRUE
    /\ table' = {}
    /\ slots' = [p \in Places |-> [k \in Kinds |-> 0]]
    /\ owed' = FALSE
    /\ phase' = [t \in Threads |-> "idle"]
    /\ cur' = [t \in Threads |-> 0]
    /\ called' = [t \in Threads |-> {}]
    /\ done' = {i \in 1..MaxChanges : i <= Len(announcements)}
    /\ undecl' = [l \in Listeners |-> "done"]
    /\ kept' = [l \in Listeners |-> IF undecl[l] = "done" THEN kept[l] ELSE Len(received[l])]
    /\ UNCHANGED <<made, told, announcements, lastTaken, calling, own, holder, since, histories,
                   regOf, from, received, pending, last, lastRefusal>>

-----------------------------------------------------------------------------

\* What an engine step of thread t may do.
\* @type: (Str) => Bool;
Engine(t) == Arrive(t) \/ Redial(t) \/ \E p \in Places : Lose(t, p)

\* A registration's walk by thread t.
\* @type: (Str) => Bool;
Walk(t) ==
    \E l \in Listeners :
        \/ RegisterInsert(t, l)
        \/ RegisterEnd(t, l)
        \/ \E p \in Places : HistoryCall(t, l, p)

\* What thread t does once it is under way, which it is not kept from for good.
\* @type: (Str) => Bool;
Deliver(t) ==
    \/ StepEnd(t) \/ Attempt(t) \/ Finish(t) \/ Release(t) \/ Recheck(t) \/ Return(t)
    \/ (\E l \in Listeners : Pick(t, l))
    \/ Walk(t)

Next ==
    \/ \E t \in Threads : Engine(t) \/ Deliver(t)
    \/ \E t \in Threads, l \in Listeners : RegisterBegin(t, l) \/ CallAndUndeclare(t, l)
    \/ \E l \in Listeners : UndeclareBegin(l) \/ UndeclareEnd(l)
    \/ Close

Spec == Init /\ [][Next]_vars

\* The dial role's own fairness: once its place is free and the bound allows, it comes back.
DialFair == WF_vars(\E t \in Threads : Redial(t))

\* An undeclare that has begun returns once it may: it is a call under way, which returns as a
\* callback does. From the listener's own call it may at once (RetireOwnCall), and the call it
\* was made from returns after it; without the part it never may, which is D4.
UndeclareFair == \A l \in Listeners : WF_vars(UndeclareEnd(l))

\* A thread under way is not starved: it ends its step, tries, calls, ends, lets go, looks
\* again, and walks a history; and an undeclare under way returns. No arrival, loss,
\* registration, start of an undeclare or close is asked to happen.
LiveSpec == Spec /\ (\A t \in Threads : WF_vars(Deliver(t))) /\ UndeclareFair /\ DialFair

\* The dial role's fairness alone, without the deliverers'.
DialOnlySpec == Spec /\ DialFair

-----------------------------------------------------------------------------
\* Every attach and detach is handed to each listener once, in its place's order, its history
\* included, and nothing after it is gone (the promise's sentences, read of the history variables).
InOrder == Svc!InOrder
AtMostOnce == Svc!AtMostOnce
NothingAfterGone == Svc!NothingAfterGone

\* Whether change i was taken.
\* @type: (Int) => Bool;
Taken(i) == \E k \in DOMAIN announcements : announcements[k] = i

\* No change is written over one not taken: every change made and not taken is the one its slot
\* holds. A close drops what the slots hold, and says nothing of it after.
\* @type: Bool;
SlotBound ==
    closed \/
    \A i \in 1..MaxChanges :
        (i <= Len(made) /\ ~Taken(i)) => slots[made[i].place][made[i].kind] = i

\* No place has more than three changes whose delivery has not ended: two held, one being told.
\* @type: Bool;
InFlightBound ==
    \A p \in Places :
        Cardinality({i \in 1..MaxChanges :
                        i <= Len(made) /\ made[i].place = p /\ i \notin done}) <= 3

\* A refusal recorded as made for a held place had no place of the pool free and at least one
\* held by a detach not taken.
\* @type: Bool;
RefusedOnlyWhenHeld ==
    lastRefusal.cause = "held" => (lastRefusal.free = {} /\ lastRefusal.held # {})

\* Two states a holding size must reach, each stated as never reached so that a run that finds
\* it violates the statement: the judge has no form for a state that must be reachable.

\* A pool place is never attached, lost and attached again.
\* @type: Bool;
PoolReuseUnreached ==
    ~\E q \in Pool, i, j, k \in 1..MaxChanges :
        /\ i < j
        /\ j < k
        /\ k <= Len(made)
        /\ made[i] = [place |-> q, kind |-> "attach"]
        /\ made[j] = [place |-> q, kind |-> "detach"]
        /\ made[k] = [place |-> q, kind |-> "attach"]

\* No arrival is refused while one place of the pool is held by a detach not taken and another
\* has a face.
\* @type: Bool;
MixedRefusalUnreached ==
    ~(lastRefusal.cause = "held" /\ lastRefusal.held # {} /\ lastRefusal.held # Pool)

\* No wake-up is lost (conn-events-model.md, section 3.2): while a slot holds a change owed is
\* set, and owed is set only while a thread is in a step, about to try, holds the hand-out, or
\* is between letting it go and its look, or while a history is under way.
\* @type: Bool;
NoLostWakeUp ==
    /\ (\E p \in Places, k \in Kinds : slots[p][k] # 0) => owed
    /\ owed =>
           \/ \E t \in Threads : phase[t] \in {"step", "attempt", "deliver", "leaving", "look"}
           \/ histories # {}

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

\* Every change a listener is owed is handed to it in the end, unless it is undeclared or the
\* session closes.
Delivered ==
    \A l \in Listeners : \A i \in 1..MaxChanges :
        (from[l] >= 0 /\ i \in Svc!OwedSet(l)) ~> (Got(l, i) \/ undecl[l] # "none" \/ closed)

\* The dial role, without its face, has it back in the end, unless the session closes.
DialReturns == ~Svc!Up(DialPlace) ~> (Svc!Up(DialPlace) \/ closed)

\* Nothing is left to deliver: no slot holds a change and no thread delivers. It must stay
\* possible from every state (AG EF Quiet, docs/adr/0115, D9).
Quiet ==
    /\ \A p \in Places, k \in Kinds : slots[p][k] = 0
    /\ \A t \in Threads : phase[t] # "deliver"

Refines == Svc!Spec

-----------------------------------------------------------------------------
\* SlotBound, InFlightBound, InOrder, AtMostOnce, NothingAfterGone, RefusedOnlyWhenHeld,
\* NoLostWakeUp and AnnouncedByNumber for every length of execution (docs/adr/0115, D3 of SCE):
\* an inductive invariant that implies the eight, checked by Apalache at the parameters of a
\* configuration (models.json), over every state it allows and not only the reachable ones.
\*
\* Why: the slots hold the changes not taken, each in its place's slot of its kind, and those are
\* the last changes made: every change taken has ended its delivery but the one being told. So the
\* least a slot holds is the next number to take, the take takes the changes in the order of their
\* numbers (SeqOrder), and the change being told is the last one taken, there being one holder of
\* the hand-out (OneDeliverer). No change is written over: a detach not taken is the last change of
\* its place, so the next change there is an attach, which is not admitted until the detach is
\* taken (HoldUntilTaken), and an attach not taken is followed at its place by a detach alone,
\* which has a slot of its own (TwoSlots). What the slots hold and whether a face stands say what
\* was last taken at each place, which is the announced state the history reads
\* (HistoryOfAnnounced). A listener's since is the count taken at its registration, and while its
\* history is under way nothing is taken (PauseForHistory, RegisterInOneSpan), so its history is
\* the promise's; the hand-out calls it with the changes above its since alone (SinceFilter). So
\* what a listener was handed is, place by place, its history then the changes taken after it
\* registered, up to the last one handed to it: a prefix of what it is owed, with nothing twice. An
\* undeclare returns only with no call of its listener under way on another thread (WaitForCall),
\* so nothing reaches it after. A slot that holds a change has owed set, and owed has a thread
\* that will take, since a thread that lets go of the hand-out looks again (LookAfterRelease). A
\* refusal is recorded held only when a place is held (CountApart).

\* Whether the last change of place p is an attach.
\* @type: (Str) => Bool;
LastIsAttach(p) ==
    \E i \in DOMAIN made :
        /\ made[i].place = p
        /\ made[i].kind = "attach"
        /\ \A j \in DOMAIN made : j > i => made[j].place # p

\* The changes whose delivery has ended: every one taken but the one a thread tells.
\* @type: Set(Int);
Ended == {i \in 1..MaxChanges : i <= Len(announcements) /\ \A t \in Threads : cur[t] # i}

\* The last change taken at place p if it is an attach, as a set of none or one.
\* @type: (Str) => Set(Int);
ToldRow(p) == IF told[p] # 0 /\ made[told[p]].kind = "attach" THEN {told[p]} ELSE {}

\* What listener l was handed: the history of the places its walk has passed, then the changes
\* above its since up to the last one the hand-out handed it.
\* @type: (Str) => Set(Int);
Handed(l) ==
    {i \in Svc!ReplayOf(from[l]) : made[i].place \notin pending[l]}
    \cup {i \in 1..MaxChanges : since[l] < i /\ i <= last[l]}

\* Whether a deliverer has still to hand listener l its change.
\* @type: (Str) => Bool;
Owes(l) == \E t \in Threads : phase[t] = "deliver" /\ since[l] < cur[t] /\ l \notin called[t]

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
    /\ phase \in [Threads -> Phases]
    /\ cur \in [Threads -> 0..MaxChanges]
    /\ called \in [Threads -> SUBSET Listeners]
    /\ calling \in [Threads -> Listeners \cup {""}]
    /\ own \in [Threads -> BOOLEAN]
    /\ announcements = Gen(MaxChanges)
    /\ done \in SUBSET (1..MaxChanges)
    /\ owed \in BOOLEAN
    /\ lastTaken \in 0..MaxChanges
    /\ since \in [Listeners -> (-1)..MaxChanges]
    /\ histories \in SUBSET Listeners
    /\ regOf \in [Threads -> Listeners \cup {""}]
    /\ from \in [Listeners -> (-1)..MaxChanges]
    /\ received = [l \in Listeners |-> Gen(MaxChanges)]
    /\ pending \in [Listeners -> SUBSET Places]
    /\ undecl \in [Listeners -> {"none", "out", "done"}]
    /\ kept \in [Listeners -> (-1)..MaxChanges]
    /\ last \in [Listeners -> (-1)..MaxChanges]
    /\ lastRefusal \in Refusals
    /\ closed \in BOOLEAN

\* @type: Bool;
IndInv ==
    \* I-types: the values the steps keep in their sets.
    /\ Len(made) <= MaxChanges
    /\ \A i \in DOMAIN made : made[i].place \in Places /\ made[i].kind \in Kinds
    /\ slots \in [Places -> [Kinds -> 0..MaxChanges]]
    /\ told \in [Places -> 0..MaxChanges]
    /\ table \subseteq Listeners
    /\ holder \subseteq Threads
    /\ phase \in [Threads -> Phases]
    /\ cur \in [Threads -> 0..MaxChanges]
    /\ called \in [Threads -> SUBSET Listeners]
    /\ calling \in [Threads -> Listeners \cup {""}]
    /\ own \in [Threads -> BOOLEAN]
    /\ owed \in BOOLEAN
    /\ lastTaken \in 0..MaxChanges
    /\ since \in [Listeners -> (-1)..MaxChanges]
    /\ histories \subseteq Listeners
    /\ regOf \in [Threads -> Listeners \cup {""}]
    /\ from \in [Listeners -> (-1)..MaxChanges]
    /\ pending \in [Listeners -> SUBSET Places]
    /\ undecl \in [Listeners -> {"none", "out", "done"}]
    /\ kept \in [Listeners -> (-1)..MaxChanges]
    /\ last \in [Listeners -> (-1)..MaxChanges]
    /\ lastRefusal \in Refusals
    /\ closed \in BOOLEAN
    \* I-order: changes taken in the order of their numbers, none before it is made; the stamp of
    \* the last change taken is the count taken.
    /\ Len(announcements) <= Len(made)
    /\ \A i \in DOMAIN announcements : announcements[i] = i
    /\ lastTaken = Len(announcements)
    \* I-one: at most one thread holds the hand-out, and the change it tells is the last one
    \* taken; a thread that tells no change holds no change, no listeners and no call. A call is
    \* of a listener whose since is below the change and that has not had it, which the call's
    \* return hands it; a call its listener undeclared itself from has handed it already.
    /\ \A t, u \in Threads : (t \in Holders /\ u \in Holders) => t = u
    /\ \A t \in Threads :
           IF phase[t] = "deliver"
             THEN cur[t] = Len(announcements) /\ cur[t] >= 1
             ELSE cur[t] = 0 /\ called[t] = {} /\ calling[t] = ""
    /\ \A t \in Threads : own[t] => calling[t] # ""
    /\ \A t \in Threads :
           calling[t] # "" =>
               /\ calling[t] \notin called[t]
               /\ 0 <= since[calling[t]]
               /\ since[calling[t]] < cur[t]
               /\ IF own[t]
                    THEN last[calling[t]] = cur[t] /\ undecl[calling[t]] # "none"
                    ELSE last[calling[t]] = cur[t] - 1
    /\ \A t \in Threads : \A l \in called[t] : 0 <= since[l] /\ since[l] < cur[t]
    \* I-ended: every change taken has ended its delivery but the one being told.
    /\ done = Ended
    \* I-slots: while the session is open, the slots hold exactly the changes made and not taken,
    \* the numbers above the count taken, each in its place's slot of its kind. Two changes not
    \* taken at one place are of two kinds, which a close keeps.
    /\ ~closed =>
           /\ \A p \in Places, k \in Kinds :
                  slots[p][k] # 0 =>
                      /\ Len(announcements) < slots[p][k]
                      /\ slots[p][k] <= Len(made)
                      /\ made[slots[p][k]].place = p
                      /\ made[slots[p][k]].kind = k
           /\ \A i \in DOMAIN made :
                  i > Len(announcements) => slots[made[i].place][made[i].kind] = i
    /\ closed => \A p \in Places, k \in Kinds : slots[p][k] = 0
    /\ \A i, j \in DOMAIN made :
           (/\ i # j
            /\ i > Len(announcements)
            /\ j > Len(announcements)
            /\ made[i].place = made[j].place)
               => made[i].kind # made[j].kind
    \* I-last: a face stands exactly where the last change of its place is an attach, and a detach
    \* not taken is the last change of its place.
    /\ \A p \in Places : Svc!Up(p) <=> LastIsAttach(p)
    /\ \A p \in Places :
           slots[p]["detach"] # 0 =>
               \A j \in DOMAIN made : j > slots[p]["detach"] => made[j].place # p
    \* I-told: each place's last change taken, 0 for none.
    /\ \A p \in Places :
           /\ told[p] <= Len(announcements)
           /\ told[p] # 0 => made[told[p]].place = p
           /\ \A j \in DOMAIN announcements : j > told[p] => made[j].place # p
    \* I-announced: while the session is open, the announced state read from each place's slots
    \* and whether a face stands is standing exactly when its last change taken is an attach, and
    \* as that attach.
    /\ ~closed => \A p \in Places : AnnouncedRow(p) = ToldRow(p)
    \* I-wake: no wake-up is lost.
    /\ NoLostWakeUp
    \* I-refused: a refusal recorded held had a held place and no free one.
    /\ RefusedOnlyWhenHeld
    \* I-table: a thread registers one listener at a time, registered and not undeclared, while
    \* idle or inside a call; the histories under way are those being registered. A listener is
    \* in the table exactly while registered, not undeclared and the session open; its since is
    \* its registration point, among the changes taken; while its history is under way nothing
    \* has been taken since it registered, and nothing handed to it by the hand-out.
    /\ \A t, u \in Threads : (regOf[t] # "" /\ regOf[t] = regOf[u]) => t = u
    /\ histories = {regOf[t] : t \in Threads} \ {""}
    /\ \A t \in Threads :
           regOf[t] # "" =>
               /\ from[regOf[t]] >= 0
               /\ undecl[regOf[t]] = "none"
               /\ phase[t] = "idle" \/ (calling[t] # "" /\ ~own[t])
    /\ \A l \in Listeners :
           /\ (l \in table) <=> (from[l] >= 0 /\ undecl[l] = "none" /\ ~closed)
           /\ from[l] <= Len(announcements)
           /\ since[l] = from[l]
           /\ from[l] < 0 => (received[l] = <<>> /\ last[l] = -1 /\ pending[l] = {})
           /\ (from[l] < 0 /\ ~closed) => undecl[l] = "none"
           /\ from[l] >= 0 => (since[l] <= last[l] /\ last[l] <= Len(announcements))
           /\ l \notin histories => pending[l] = {}
           /\ l \in histories =>
                  /\ from[l] = Len(announcements)
                  /\ last[l] = since[l]
           \* A listener in the table has been handed every change taken above its since, but
           \* the one a deliverer has still to hand it.
           /\ l \in table =>
                  last[l] = IF Owes(l) THEN Len(announcements) - 1 ELSE Len(announcements)
           \* I-gone, the state form of NothingAfterGone: once its undeclare returned, no thread
           \* but its own, in the call it was undeclared from, is calling it, and it holds what it
           \* held then.
           /\ undecl[l] = "done" =>
                  /\ kept[l] = Len(received[l])
                  /\ \A t \in Threads : calling[t] = l => own[t]
           /\ undecl[l] # "done" => kept[l] = -1
           \* I-handed: what it was handed is, place by place, Handed(l) in number order.
           /\ from[l] >= 0 =>
                  /\ \A k \in DOMAIN received[l] :
                         1 <= received[l][k] /\ received[l][k] <= Len(made)
                  /\ \A p \in Places :
                         Svc!OfPlace(received[l], p) = Svc!OfPlace(Svc!BySeq(Handed(l)), p)
    \* I-closed: once closed, every listener is gone, no thread tells, tries, calls or registers,
    \* and nothing is owed.
    /\ closed =>
           /\ \A t \in Threads : phase[t] = "idle" /\ regOf[t] = ""
           /\ \A l \in Listeners : undecl[l] = "done"
           /\ ~owed
====
