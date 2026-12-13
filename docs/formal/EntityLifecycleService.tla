------------------------ MODULE EntityLifecycleService ------------------------
(***************************************************************************)
(* What a C program written to the zenoh-pico preset's API may rely on of   *)
(* the life of what it declares, and of the calls it makes from several    *)
(* threads and from inside a callback (level 1 of SCE ADR 0115, D1). No    *)
(* lock, table, count, task or function of an implementation is in it.     *)
(*                                                                         *)
(* PicoApiService states an undeclaration and a close as single steps      *)
(* after which no callback runs (its WaitsForCallbacks). This module       *)
(* splits each call into its begin and its return, puts the calls on       *)
(* threads, and adds what that grain shows: a callback running while       *)
(* another thread ends its entity, an end asked from inside a callback,    *)
(* the closure's drop, and the answer of each refused call.                *)
(*                                                                         *)
(* ROWS. A subscriber, a queryable, a liveliness subscriber (Decls) and a  *)
(* get (Gets) each hold the program's closure: a callback (a sample, a     *)
(* query, a reply) and its drop. A publisher and a liveliness token        *)
(* (Plain) hold none. A get's drop is its end (the dropper): the program   *)
(* learns there that no reply will come.                                   *)
(*                                                                         *)
(* DECLARE. On an open session a declaration or a get is taken and answers *)
(* OK. Once a close has begun it is refused: it answers CLOSED, nothing of *)
(* it is called, and its closure is dropped once, before it returns.       *)
(*                                                                         *)
(* CALLS. A callback of a row begins only while the row is live: no call   *)
(* begins once an end of it was asked (an undeclaration or a drop of its   *)
(* handle, a close, a get's Final or timeout). Calls may run on several    *)
(* threads at once, and within one another on one thread (a put made in a  *)
(* subscriber's callback reaches that subscriber again at once).           *)
(*                                                                         *)
(* THE DROP. A row's closure is dropped exactly once (DropOnce), after the *)
(* last call of its callback has returned (DropAfterCalls), and only once  *)
(* an end of the row was asked; every row whose end was asked is dropped   *)
(* (Ends). For a get this is the dropper: once, after its last reply call. *)
(*                                                                         *)
(* UNDECLARE AND DROP OF A HANDLE. z_undeclare_* and z_*_drop end the row  *)
(* their handle holds and leave the handle a gravestone; the drop is the   *)
(* undeclaration with its answer not returned. Made outside any callback,  *)
(* the call returns once no call of the row runs on any thread and its     *)
(* closure has been dropped (NothingAfterEnd). It answers OK when it ended *)
(* the row, CLOSED when a close had ended it, and UNKNOWN on a gravestone, *)
(* changing nothing.                                                       *)
(*                                                                         *)
(* CLOSE. z_close (and z_session_drop, which closes) ends every row, token *)
(* and publisher of the session. Made outside any callback, it returns     *)
(* once no call of any row runs on any thread and every closure has been   *)
(* dropped; a close of a closed session answers OK at once.                *)
(*                                                                         *)
(* FROM INSIDE A CALLBACK an undeclaration or a close, of the callback's   *)
(* own row or of another, returns. Two forms, chosen by InsideWaits:       *)
(*   FALSE: the call does not wait. Calls of what it ended that run on     *)
(*     other threads end after it returns, and the closure is dropped      *)
(*     after the last of them, and the caller's own, has returned. A       *)
(*     program frees a context in the closure's drop, not after the call.  *)
(*     No order is asked of the program: no wait of the API waits for a    *)
(*     thread that waits for it.                                           *)
(*   TRUE: the call waits for the calls of what it ended on other threads, *)
(*     never for those of its own thread (docs/c-abi-architecture.md,      *)
(*     section 8.5). It holds only for a program that never makes two      *)
(*     threads wait for each other (ProgramOrder): two callbacks that each *)
(*     undeclare the other's entity wait for ever.                         *)
(* Either way the closure of a row ended from inside its own callback is   *)
(* dropped once that callback, on that thread, has returned.               *)
(*                                                                         *)
(* PROGRESS. Every undeclaration and close returns, every closure of a row *)
(* whose end was asked is dropped, and every get ends (its timeout comes), *)
(* so long as every callback returns (the fairness of LiveSpec) and, in    *)
(* the form InsideWaits, the program keeps ProgramOrder.                   *)
(*                                                                         *)
(* What zenoh-pico 1.10.2 does, which this is read against:                *)
(*   an undeclaration waits until the closure of its subscription is       *)
(*   dropped, `vendor/zenoh-pico/src/net/primitives.c` @ `? _z_sync_group_wait(&sub->_callback_drop_sync_group)` *)
(*   which is when no holder of the subscription is left,                 *)
(*   `vendor/zenoh-pico/src/collections/sync_group.c` @ `return _z_sync_group_state_rc_weak_count(&sync_group->_state) == 0;` *)
(*   a delivery holding one across the callback,                           *)
(*   `vendor/zenoh-pico/src/session/subscription.c` @ `_z_subscription_rc_t sub_clone = _z_subscription_rc_clone(sub);` *)
(*   and the drop runs with the last of them,                              *)
(*   `vendor/zenoh-pico/src/session/subscription.c` @ `sub->_dropper(sub->_arg);` *)
(*   so an undeclaration from inside the subscriber's own callback waits   *)
(*   for that callback, which waits for it: with threads it never returns, *)
(*   without them the wait answers an error,                               *)
(*   `vendor/zenoh-pico/src/collections/sync_group.c` @ `return _Z_ERR_GENERIC;` *)
(*   This promise returns instead, in both forms; EntityLifecycles shows   *)
(*   a wait that counts the caller's own call never returning              *)
(*   (EntityLifecycles_without_inside_skips.cfg).                          *)
(*   A close waits for every callback of the session,                      *)
(*   `vendor/zenoh-pico/src/session/utils.c` @ `this is the only way to guarantee that after _z_session_close returns,` *)
(*   `vendor/zenoh-pico/src/session/utils.c` @ `_z_sync_group_wait(&zn->_callback_drop_sync_group);` *)
(*   and z_session_drop closes,                                            *)
(*   `vendor/zenoh-pico/src/api/api.c` @ `// force closing of the session (since it might not do it automatically due to temporary pending rc copies)` *)
(*   the drop of a handle is its undeclaration,                            *)
(*   `vendor/zenoh-pico/src/api/api.c` @ `void _z_subscriber_drop(_z_subscriber_t *sub) {` *)
(*   an undeclaration on a gravestone answers _Z_ERR_ENTITY_UNKNOWN,       *)
(*   `vendor/zenoh-pico/src/net/primitives.c` @ `if (sub == NULL || _Z_RC_IS_NULL(&sub->_zn)) {` *)
(*   and once the session is closed _Z_ERR_SESSION_CLOSED, at once, with   *)
(*   no wait (this promise waits, as it does before the close),            *)
(*   `vendor/zenoh-pico/src/net/primitives.c` @ `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&sub->_zn);` *)
(*   a declaration on a closed session is refused, its closure dropped     *)
(*   once, `vendor/zenoh-pico/src/session/subscription.c` @ `if (_z_session_mutex_lock_if_open(zn) != _Z_RES_OK) {` *)
(*   answering _Z_ERR_SYSTEM_OUT_OF_MEMORY for a subscriber, where wz's    *)
(*   refusal Closed is _Z_ERR_SESSION_CLOSED (docs/c-abi-architecture.md,  *)
(*   P10): CLOSED here names the refusal, the preset's table its code;     *)
(*   and a get's dropper runs at its Final,                                *)
(*   `vendor/zenoh-pico/src/session/query.c` @ `pen_qry->_dropper(pen_qry->_arg);` *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   ProgramOrder, in the form InsideWaits only: no two threads each wait, *)
(*     from inside a callback, for a call the other is inside of. It is    *)
(*     the program's part, as an order of its own locks is.                *)
(*   The fairness of LiveSpec: every callback returns, and a get's timeout *)
(*     comes.                                                              *)
(*                                                                         *)
(* Not in it: the samples, replies and queries themselves (PicoApiService  *)
(* and QueryFinalService); a query a queryable keeps past its callback; a  *)
(* background declaration, whose row ends with the close alone; matching   *)
(* listeners, connectivity listeners and the advanced entities, whose rows *)
(* keep the same promise; a get's cancellation; two sessions.              *)
(***************************************************************************)
EXTENDS Naturals, Sequences, FiniteSets

CONSTANTS Threads,      \* the program's threads, the library's own among them
          Decls,        \* subscribers, queryables, liveliness subscribers
          Gets,         \* gets, each with its reply closure
          Plain,        \* publishers and liveliness tokens: a handle, no closure
          MaxDepth,     \* calls one thread may be inside of, for a finite exploration
          InsideWaits,  \* an end asked from inside a callback waits for other threads' calls
          ProgramOrder  \* the program makes no two threads wait for each other

VARIABLES session, \* open, closing (a close begun) or closed (a close returned)
          life,    \* life[e]: none, live, ending (its end asked, not dropped), ended or refused
          handle,  \* handle[e]: none, held or moved (a gravestone), for Decls and Plain
          stack,   \* stack[t]: the calls thread t is inside of, innermost last
          drops,   \* drops[r]: how often the closure of r was dropped
          said,    \* said[t]: what the last call thread t returned from answered
          cause    \* cause[e]: what ended e

vars == <<session, life, handle, stack, drops, said, cause>>

Rows == Decls \cup Gets
Handled == Decls \cup Plain
Entities == Rows \cup Plain

Frame(k, e) == [k |-> k, e |-> e]
Top(t) == stack[t][Len(stack[t])]
Pop(t) == SubSeq(stack[t], 1, Len(stack[t]) - 1)
\* A thread acts when it waits in no call of the API: in the program, or in a callback.
Free(t) == IF stack[t] = <<>> THEN TRUE ELSE Top(t).k = "call"
Own(t, r) == \E i \in 1..Len(stack[t]) : stack[t][i] = Frame("call", r)
Others(t, r) == \E u \in Threads \ {t} : Own(u, r)
Inside(t) == \E i \in 1..Len(stack[t]) : stack[t][i].k = "call"
Waiting(t) == stack[t] # <<>> /\ Top(t).k \in {"undeclare", "close"}

\* The threads the end thread t waits in waits for, by the promise's form.
WaitsOn(t) == IF ~Waiting(t) \/ (Inside(t) /\ ~InsideWaits) THEN {}
              ELSE IF Top(t).k = "undeclare"
                   THEN {u \in Threads \ {t} : Own(u, Top(t).e)}
                   ELSE {u \in Threads \ {t} : \E r \in Rows : Own(u, r)}
RECURSIVE Reach(_, _)
Reach(S, n) == IF n = 0 THEN S ELSE Reach(S \cup UNION {WaitsOn(u) : u \in S}, n - 1)
\* Threads that wait for one another, each for ever.
Cycle == \E t \in Threads : t \in Reach(WaitsOn(t), Cardinality(Threads))

\* An end of r thread t waits in may return: at once from inside a callback in the form
\* that does not wait; else once no other thread is inside a call of r and its closure
\* has been dropped, or is left to the caller's own call of it.
Ready(t, r) == IF Inside(t) /\ ~InsideWaits THEN TRUE
               ELSE ~Others(t, r) /\ (life[r] # "ending" \/ Own(t, r))

Init == /\ session = "open"
        /\ life = [e \in Entities |-> "none"]
        /\ handle = [e \in Handled |-> "none"]
        /\ stack = [t \in Threads |-> <<>>]
        /\ drops = [r \in Rows |-> 0]
        /\ said = [t \in Threads |-> "none"]
        /\ cause = [e \in Entities |-> "none"]

\* z_declare_*, z_liveliness_declare_token, z_get: taken on an open session, else refused.
Declare(t, e) ==
    /\ Free(t) /\ life[e] = "none"
    /\ IF session = "open"
       THEN /\ life' = [life EXCEPT ![e] = "live"]
            /\ handle' = IF e \in Handled THEN [handle EXCEPT ![e] = "held"] ELSE handle
            /\ said' = [said EXCEPT ![t] = "OK"]
            /\ UNCHANGED drops
       ELSE /\ life' = [life EXCEPT ![e] = "refused"]
            /\ drops' = IF e \in Rows THEN [drops EXCEPT ![e] = 1] ELSE drops
            /\ said' = [said EXCEPT ![t] = "CLOSED"]
            /\ UNCHANGED handle
    /\ UNCHANGED <<session, stack, cause>>

\* z_undeclare_* or z_*_drop of a handle.
Undeclare(t, e) ==
    /\ Free(t) /\ handle[e] # "none"
    /\ handle' = [handle EXCEPT ![e] = "moved"]
    /\ CASE handle[e] = "moved" ->
              /\ said' = [said EXCEPT ![t] = "UNKNOWN"]
              /\ UNCHANGED <<life, stack, cause>>
         [] e \in Plain ->
              /\ said' = [said EXCEPT ![t] = IF life[e] = "live" THEN "OK" ELSE "CLOSED"]
              /\ life' = [life EXCEPT ![e] = "ended"]
              /\ cause' = IF life[e] = "live" THEN [cause EXCEPT ![e] = "undeclare"] ELSE cause
              /\ UNCHANGED stack
         [] OTHER ->
              /\ life' = IF life[e] = "live" THEN [life EXCEPT ![e] = "ending"] ELSE life
              /\ cause' = IF life[e] = "live" THEN [cause EXCEPT ![e] = "undeclare"] ELSE cause
              /\ stack' = [stack EXCEPT ![t] = Append(@, Frame("undeclare", e))]
              /\ UNCHANGED said
    /\ ProgramOrder => ~Cycle'
    /\ UNCHANGED <<session, drops>>

\* z_close, and z_session_drop.
BeginClose(t) ==
    /\ Free(t)
    /\ IF session = "closed"
       THEN /\ said' = [said EXCEPT ![t] = "OK"]
            /\ UNCHANGED <<session, life, stack, cause>>
       ELSE /\ session' = "closing"
            /\ life' = [e \in Entities |->
                          IF life[e] = "live" THEN IF e \in Plain THEN "ended" ELSE "ending"
                          ELSE life[e]]
            /\ cause' = [e \in Entities |-> IF life[e] = "live" THEN "close" ELSE cause[e]]
            /\ stack' = [stack EXCEPT ![t] = Append(@, Frame("close", t))]
            /\ UNCHANGED said
    /\ ProgramOrder => ~Cycle'
    /\ UNCHANGED <<handle, drops>>

\* An undeclaration or a close returns.
ReturnWait(t) ==
    /\ Waiting(t)
    /\ IF Top(t).k = "undeclare"
       THEN /\ Ready(t, Top(t).e)
            /\ said' = [said EXCEPT ![t] =
                          IF cause[Top(t).e] = "undeclare" THEN "OK" ELSE "CLOSED"]
            /\ UNCHANGED session
       ELSE /\ \A r \in Rows : life[r] # "live" /\ Ready(t, r)
            /\ said' = [said EXCEPT ![t] = "OK"]
            /\ session' = "closed"
    /\ stack' = [stack EXCEPT ![t] = Pop(t)]
    /\ UNCHANGED <<life, handle, drops, cause>>

\* A callback of r begins on thread t: a sample, a query or a reply.
CallBegin(t, r) ==
    /\ Free(t) /\ life[r] = "live" /\ Len(stack[t]) < MaxDepth
    /\ stack' = [stack EXCEPT ![t] = Append(@, Frame("call", r))]
    /\ UNCHANGED <<session, life, handle, drops, said, cause>>

CallEnd(t) ==
    /\ stack[t] # <<>> /\ Top(t).k = "call"
    /\ stack' = [stack EXCEPT ![t] = Pop(t)]
    /\ UNCHANGED <<session, life, handle, drops, said, cause>>

\* The closure of a row whose end was asked is dropped, no call of it running.
Drop(r) ==
    /\ life[r] = "ending" /\ \A t \in Threads : ~Own(t, r)
    /\ life' = [life EXCEPT ![r] = "ended"]
    /\ drops' = [drops EXCEPT ![r] = @ + 1]
    /\ UNCHANGED <<session, handle, stack, said, cause>>

\* A get's Final arrives, or its timeout comes.
GetEnd(g, c) ==
    /\ life[g] = "live"
    /\ life' = [life EXCEPT ![g] = "ending"]
    /\ cause' = [cause EXCEPT ![g] = c]
    /\ UNCHANGED <<session, handle, stack, drops, said>>

Next == \/ \E t \in Threads :
              \/ \E e \in Entities : Declare(t, e)
              \/ \E e \in Handled : Undeclare(t, e)
              \/ \E r \in Rows : CallBegin(t, r)
              \/ CallEnd(t) \/ ReturnWait(t) \/ BeginClose(t)
        \/ \E r \in Rows : Drop(r)
        \/ \E g \in Gets, c \in {"final", "timeout"} : GetEnd(g, c)

Spec == Init /\ [][Next]_vars

LiveSpec == /\ Spec
            /\ \A t \in Threads : WF_vars(CallEnd(t)) /\ WF_vars(ReturnWait(t))
            \* the gets picked out of the rows, as TLC refuses a property over an empty set
            /\ \A r \in Rows : /\ WF_vars(Drop(r))
                              /\ WF_vars(r \in Gets /\ GetEnd(r, "timeout"))

=============================================================================
