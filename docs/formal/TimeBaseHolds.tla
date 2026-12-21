---------------------------- MODULE TimeBaseHolds ----------------------------
(***************************************************************************)
(* How a program's time base is read with no lock and let go of, and how a *)
(* session's engine keeps the readings of its clock inside the holds of    *)
(* the time base (level 2 of SCE ADR 0115, D2).                            *)
(*                                                                         *)
(* The time base keeps an EPOCH, odd while a lease is installed, whose     *)
(* value names the lease, the program's read, a MARK, the latest time a    *)
(* reading gave, and a count of HOLDS. A reading loads the epoch and gives *)
(* Top when it names another lease; else it calls the program, loads the   *)
(* mark, gives it when the program's time is no later, and else raises it  *)
(* to the program's time. The last hold's drop moves the epoch on, starts  *)
(* the mark again from 0 and drops the program's read.                     *)
(*                                                                         *)
(* The program holds the time base; a session's engine holds it as well,   *)
(* by the watch of its word that the clock moved on (TimeBaseWatch, a node *)
(* of the time base's one list of watches), which it takes at its open.    *)
(* Each thread that reads the session's clock beside it holds the ENGINE   *)
(* for its readings, so the engine closes only after them; the close lets  *)
(* go of the PARTS of its state, any of which may read the clock as it     *)
(* goes, and of the word's watch LAST.                                     *)
(*                                                                         *)
(* Each constant that is a part of the protocol can be switched off, and   *)
(* TLC must then find a violation.                                         *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   Each access to the epoch, the mark and the count is one step, in one  *)
(*     order every thread sees. Under the language's memory model the      *)
(*     orders the code gives them (the install's Release against the       *)
(*     reading's Acquire, the drops' AcqRel) are held by the model checker *)
(*     over the code itself, crates/wz-node-time/src/time_base.rs, module  *)
(*     tests::interleavings, and by Miri over the test of a close against  *)
(*     the program's drop there; this model holds the protocol they order. *)
(*   A reference is taken under the contract of TimeBaseHold::time         *)
(*     (time_base.rs:768): the session's clock is made of the same time    *)
(*     base as its word (crates/wz-capi-c/src/session/coop_engine.rs:1239, *)
(*     :1335; crates/wz-capi-coop/src/time_base.rs:54, :94), and each copy *)
(*     of it lies in the session's state or in a thread that holds the     *)
(*     engine.                                                             *)
(*   The threads of the session's pool hold the engine for each call they  *)
(*     make of it (crates/wz-capi-coop/src/engine/owners.rs:1239, :1265,   *)
(*     through the engine's PooledSession, engine.rs:7613), and its other  *)
(*     reading threads hold it as well; the engine's state is let go of at *)
(*     its last hold's drop (engine.rs:26785).                             *)
(*   The open's watch of the session's wake is replaced before the parts   *)
(*     go (crates/wz-capi-coop/src/engine/open.rs:304); that order is the  *)
(*     wake's, not the clock's, and is not modelled.                       *)
(*   A wait holds no time base and is not modelled: once the last hold     *)
(*     goes, it reads the time base as past every deadline.                *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS Readers,       \* the threads that read the session's clock beside it: the pool's threads,
                         \* the lease's and the paths' tasks, the autoconnect
          Close,         \* the close of the engine's state, which reads the clock as a part goes
          Late,          \* a copy of the clock read after the last hold's drop returned
          MaxTime,       \* the program's latest time, for a finite exploration
          MaxLeases,     \* the leases installed one after another
          MaxReads,      \* the readings each thread makes
          LastHoldOrder, \* the word's watch goes after every part (open.rs:300-304)
          EngineHold,    \* a reading thread holds the engine (owners.rs:1239, :1265)
          EpochCheck,    \* a reading of another lease gives Top (time_base.rs:610)
          MarkReset,     \* the last hold's drop starts the mark from 0 (time_base.rs:720)
          Mark           \* a reading gives the mark when it is later (time_base.rs:618-624)

Threads == Readers \cup {Close, Late}

Top == MaxTime + 1

Max(a, b) == IF a >= b THEN a ELSE b

Idle == "idle"

VARIABLES epoch,     \* TimeBase::epoch
          prog,      \* the lease whose program the time base holds; 0 when it holds none
          clock,     \* the program's time
          mark,      \* TimeBase::last_ns
          holders,   \* TimeBase::holders
          fresh,     \* no reading has raised the mark since the standing lease was installed
          given,     \* the latest time a reading of the standing lease gave and returned
          progHold,  \* the program holds the time base
          engine,    \* none, open, closing or closed: the session's engine
          sref,      \* the lease the session's clock reads; 0 before the open
          eheld,     \* eheld[r]: the thread r holds the engine
          closing,   \* the step the close of the state is at
          pc,        \* pc[t]: where the reading of t is
          ref,       \* ref[t]: the lease the reading of t reads through
          cval,      \* cval[t]: what the program gave the reading of t
          reads,     \* reads[t]: the readings t made
          got,       \* got[t]: what the last reading of t gave
          win,       \* win[t]: the program's times since the reading of t was called
          floor,     \* floor[t]: the latest time given before the reading of t was called
          ended,     \* ended[t]: the lease of the reading of t had ended when it was called
          bad,       \* a reading called a program not of its lease
          back,      \* a reading gave an earlier time than one that returned before it was called
          stale      \* a reading of a lease that had ended gave a time

tb == <<epoch, prog, clock, mark, holders, fresh, given>>
eng == <<progHold, engine, sref, eheld, closing>>
rd == <<pc, ref, cval, reads, got, win, floor, ended>>
hist == <<bad, back, stale>>
vars == <<tb, eng, rd, hist>>

Lease == (epoch + 1) \div 2

Stands(l) == epoch = 2 * l - 1

Init == /\ epoch = 0 /\ prog = 0 /\ clock = 0 /\ mark = 0 /\ holders = 0
        /\ fresh = FALSE /\ given = 0
        /\ progHold = FALSE /\ engine = "none" /\ sref = 0
        /\ eheld = [r \in Readers |-> FALSE] /\ closing = "none"
        /\ pc = [t \in Threads |-> Idle] /\ ref = [t \in Threads |-> 0]
        /\ cval = [t \in Threads |-> 0] /\ reads = [t \in Threads |-> 0]
        /\ got = [t \in Threads |-> 0] /\ win = [t \in Threads |-> {}]
        /\ floor = [t \in Threads |-> 0] /\ ended = [t \in Threads |-> FALSE]
        /\ bad = FALSE /\ back = FALSE /\ stale = FALSE

-----------------------------------------------------------------------------
\* Let go of one hold (TimeBase::let_go, time_base.rs:703); the last retires the lease
\* (TimeBase::retire, :716): the epoch moves on, the mark starts again, the program's read goes.
LetGo ==
    /\ holders' = holders - 1
    /\ IF holders = 1
         THEN /\ epoch' = epoch + 1
              /\ prog' = 0
              /\ mark' = IF MarkReset THEN 0 ELSE mark
              /\ fresh' = FALSE
         ELSE UNCHANGED <<epoch, prog, mark, fresh>>

\* The program makes a time base: the storage it gives takes its read (TimeBase::install, :551).
Install ==
    /\ epoch % 2 = 0 /\ Lease < MaxLeases
    /\ epoch' = epoch + 1
    /\ prog' = Lease + 1
    /\ clock' \in 0..MaxTime
    /\ holders' = 1
    /\ progHold' = TRUE
    /\ fresh' = TRUE
    /\ given' = 0
    /\ UNCHANGED <<mark, engine, sref, eheld, closing, rd, hist>>

\* The program moves its time, on or back.
SetClock(c) ==
    /\ prog # 0 /\ c # clock
    /\ clock' = c
    /\ win' = [t \in Threads |-> IF pc[t] # Idle THEN win[t] \cup {c} ELSE win[t]]
    /\ UNCHANGED <<epoch, prog, mark, holders, fresh, given, eng, pc, ref, cval, reads, got,
                   floor, ended, hist>>

\* The program drops its hold (TimeBaseHold's drop, :907).
ProgramDrop ==
    /\ progHold
    /\ progHold' = FALSE
    /\ LetGo
    /\ UNCHANGED <<clock, given, engine, sref, eheld, closing, rd, hist>>

\* A session opens on the first lease: the watch of its word is a hold
\* (crates/wz-capi-coop/src/time_base.rs, clock_moves; TimeBaseWatch::new).
Open ==
    /\ engine = "none" /\ progHold /\ epoch = 1
    /\ engine' = "open"
    /\ sref' = 1
    /\ holders' = holders + 1
    /\ UNCHANGED <<epoch, prog, clock, mark, fresh, given, progHold, eheld, closing, rd, hist>>

\* A reading thread takes the engine for a call, and lets it go between calls.
Take(r) ==
    /\ EngineHold /\ engine = "open" /\ ~eheld[r] /\ reads[r] < MaxReads
    /\ eheld' = [eheld EXCEPT ![r] = TRUE]
    /\ UNCHANGED <<tb, progHold, engine, sref, closing, rd, hist>>

Leave(r) ==
    /\ eheld[r] /\ pc[r] = Idle
    /\ eheld' = [eheld EXCEPT ![r] = FALSE]
    /\ UNCHANGED <<tb, progHold, engine, sref, closing, rd, hist>>

\* The engine's last hold goes: its state is let go of (open::let_go_state, open.rs:252), the
\* word's watch taken out of the config first (:300-304) and dropped after every part.
Close_ ==
    /\ engine = "open"
    /\ EngineHold => \A r \in Readers : ~eheld[r]
    /\ engine' = "closing"
    /\ closing' = IF LastHoldOrder THEN "parts" ELSE "word"
    /\ UNCHANGED <<tb, progHold, sref, eheld, rd, hist>>

\* The parts of the state have gone (open.rs:313-353), each read of the clock among them ended.
PartsDone ==
    /\ closing = "parts" /\ pc[Close] = Idle
    /\ closing' = IF LastHoldOrder THEN "word" ELSE "done"
    /\ engine' = IF LastHoldOrder THEN engine ELSE "closed"
    /\ UNCHANGED <<tb, progHold, sref, eheld, rd, hist>>

\* The word's watch goes, a hold let go of.
WordDrop ==
    /\ closing = "word"
    /\ LetGo
    /\ closing' = IF LastHoldOrder THEN "done" ELSE "parts"
    /\ engine' = IF LastHoldOrder THEN "closed" ELSE engine
    /\ UNCHANGED <<clock, given, progHold, sref, eheld, rd, hist>>

-----------------------------------------------------------------------------
\* A reading through the reference of the session's clock, or of the late copy, from its call
\* to its return (TimeBase::now_ns, time_base.rs:608-625).
RefOf(t) == IF t = Late THEN 1 ELSE sref

CanBegin(t) ==
    /\ reads[t] < MaxReads
    /\ CASE t = Close -> closing = "parts"
          [] t = Late -> epoch >= 2
          [] OTHER -> engine # "none" /\ (EngineHold => eheld[t])

Begin(t) ==
    /\ pc[t] = Idle /\ CanBegin(t)
    /\ pc' = [pc EXCEPT ![t] = "begun"]
    /\ ref' = [ref EXCEPT ![t] = RefOf(t)]
    /\ reads' = [reads EXCEPT ![t] = @ + 1]
    /\ win' = [win EXCEPT ![t] = {clock}]
    /\ floor' = [floor EXCEPT ![t] = IF Stands(RefOf(t)) THEN given ELSE 0]
    /\ ended' = [ended EXCEPT ![t] = ~Stands(RefOf(t))]
    /\ UNCHANGED <<tb, eng, cval, got, hist>>

\* The reading of t returns v.
Finish(t, v) ==
    /\ pc' = [pc EXCEPT ![t] = Idle]
    /\ got' = [got EXCEPT ![t] = v]
    /\ win' = [win EXCEPT ![t] = {}]
    /\ back' = (back \/ (v # Top /\ v < floor[t]))
    /\ stale' = (stale \/ (ended[t] /\ v # Top))

\* The epoch's Acquire load (:610).
Check(t) ==
    /\ pc[t] = "begun"
    /\ IF EpochCheck /\ ~Stands(ref[t])
         THEN /\ Finish(t, Top)
              /\ UNCHANGED <<tb, eng, ref, cval, reads, floor, ended, bad>>
         ELSE /\ pc' = [pc EXCEPT ![t] = "checked"]
              /\ UNCHANGED <<tb, eng, ref, cval, reads, got, win, floor, ended, hist>>

\* The program's read is called (:615).
Call(t) ==
    /\ pc[t] = "checked"
    /\ pc' = [pc EXCEPT ![t] = "called"]
    /\ cval' = [cval EXCEPT ![t] = clock]
    /\ bad' = (bad \/ prog # ref[t])
    /\ UNCHANGED <<tb, eng, ref, reads, got, win, floor, ended, back, stale>>

\* The mark's load, and the return of a time no later than it (:618-621).
Load(t) ==
    /\ pc[t] = "called"
    /\ IF Mark /\ cval[t] > mark
         THEN /\ pc' = [pc EXCEPT ![t] = "raising"]
              /\ UNCHANGED <<tb, eng, ref, cval, reads, got, win, floor, ended, hist>>
         ELSE LET v == IF Mark THEN mark ELSE cval[t] IN
              /\ Finish(t, v)
              /\ given' = IF Stands(ref[t]) THEN Max(given, v) ELSE given
              /\ UNCHANGED <<epoch, prog, clock, mark, holders, fresh, eng, ref, cval, reads,
                             floor, ended, bad>>

\* The mark's fetch_max, and the return of the later of the two (:624).
Raise(t) ==
    /\ pc[t] = "raising"
    /\ LET v == Max(mark, cval[t]) IN
         /\ mark' = v
         /\ fresh' = FALSE
         /\ Finish(t, v)
         /\ given' = IF Stands(ref[t]) THEN Max(given, v) ELSE given
    /\ UNCHANGED <<epoch, prog, clock, holders, eng, ref, cval, reads, floor, ended, bad>>

-----------------------------------------------------------------------------
Next ==
    \/ Install \/ ProgramDrop \/ \E c \in 0..MaxTime : SetClock(c)
    \/ Open \/ Close_ \/ PartsDone \/ WordDrop
    \/ \E r \in Readers : Take(r) \/ Leave(r)
    \/ \E t \in Threads : Begin(t) \/ Check(t) \/ Call(t) \/ Load(t) \/ Raise(t)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* No reading calls a program whose read went, nor the program of another lease.
NoReleasedCall == ~bad

\* A reading called after another returned gives no earlier time.
NeverBack == ~back

\* A reading through a lease that had ended when it was called gives Top.
EndedReadsTop == ~stale

\* A lease no reading has raised the mark of reads it from 0.
NewLeaseFromZero == fresh => mark = 0

-----------------------------------------------------------------------------
\* What the protocol implements (SCE ADR 0115, D2): the service a reader relies on.
Service == INSTANCE TimeBaseService WITH
    Readers <- Threads,
    MaxTime <- MaxTime,
    lease <- Lease,
    holds <- holders,
    clock <- clock,
    shown <- mark,
    ask <- [t \in Threads |-> IF pc[t] = Idle THEN 0 ELSE ref[t]],
    window <- win,
    got <- got

Refines == Service!Spec

=============================================================================
