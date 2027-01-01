---- MODULE TransportChartLeaseCloseFlat ----
\* The document sources/session/proposed/transport.scxml as the tables of AppendixD.tla and Appendix D
\* evaluated over them ahead of the checker (docs/adr/0156, D17), written by
\* `sce-codegen model --flat`: regenerate it, never edit it. Row r of
\* DocTransitions is the transition the generated code numbers r - 1
\* (sce-build/src/document_tables.rs): the written transitions by state in
\* document order, then the initial transition of each compound state, the
\* default transition of each <history>, and the document's own. A block of
\* executable content is named by where it is written, and a condition by
\* its expression. An event is a variant whose tag is its name written as an
\* identifier. Each operator after the tables is AppendixD.tla's of the same
\* name with what the tables fix computed (a partial evaluation, Jones,
\* Gomard and Sestoft 1993): the configuration is the record active of one
\* flag a state, each history's value is one too (recorded), each queue is a
\* record of as many slots as its capacity, and a selection picks a row or 0
\* for each atomic state in document order. The
\* module TransportChartLeaseClose instantiates AppendixD.tla over the same tables and checks
\* that every step of this one is Appendix D's (Refines).
\* sce-semantics-sha256: 58240be01fca8d1a4b1f8ed59e7c522465d95a3a19951fe2f781c8a37cecd2e5
EXTENDS DocumentTables, Effects, TransportChartLeaseCloseAssumptions

(*
  @typeAlias: data = {heard_ms: Int, sent_ms: Int, armed_heard_ms: Int, armed_sent_ms: Int, dial_ms: Int, open_bound_ms: Int, init_ack_step_ms: Int, open_ack_step_ms: Int, accept_bound_ms: Int, init_syn_step_ms: Int, open_syn_step_ms: Int, closing_ms: Int, backoff_ms: Int, lease_ms: Int, keepalive_ms: Int, join_interval_ms: Int, close_reason: Int};
  @typeAlias: event =
          Ev_(UNIT)
        | Ev_accepting_2einactivity__timeout(UNIT)
        | Ev_admission_2eauth__refused(UNIT)
        | Ev_admission_2elink__cap(UNIT)
        | Ev_admission_2esession__cap(UNIT)
        | Ev_admission_2eto__self(UNIT)
        | Ev_backoff_2eover(UNIT)
        | Ev_closing_2etimeout(UNIT)
        | Ev_departure_2etold(UNIT)
        | Ev_dial_2eended(UNIT)
        | Ev_dial_2eexhausted(UNIT)
        | Ev_dial_2egone(UNIT)
        | Ev_dial_2emade(UNIT)
        | Ev_dial_2enext(UNIT)
        | Ev_dial_2etimeout(UNIT)
        | Ev_done_2estate_2eAccepting(UNIT)
        | Ev_done_2estate_2eAwaitingInitSyn(UNIT)
        | Ev_done_2estate_2eBackoff(UNIT)
        | Ev_done_2estate_2eClosed(UNIT)
        | Ev_done_2estate_2eClosing(UNIT)
        | Ev_done_2estate_2eDeparting(UNIT)
        | Ev_done_2estate_2eDialing(UNIT)
        | Ev_done_2estate_2eEstablished(UNIT)
        | Ev_done_2estate_2eGotInitAck(UNIT)
        | Ev_done_2estate_2eGroupOpening(UNIT)
        | Ev_done_2estate_2eGroupRunning(UNIT)
        | Ev_done_2estate_2eGroupStopped(UNIT)
        | Ev_done_2estate_2eHeld(UNIT)
        | Ev_done_2estate_2eIdle(UNIT)
        | Ev_done_2estate_2eMemberActive(UNIT)
        | Ev_done_2estate_2eMemberExpired(UNIT)
        | Ev_done_2estate_2eOpening(UNIT)
        | Ev_done_2estate_2eReleased(UNIT)
        | Ev_done_2estate_2eSentInitAck(UNIT)
        | Ev_done_2estate_2eSentInitSyn(UNIT)
        | Ev_error_2eexecution(UNIT)
        | Ev_establishment_2eext__rejected(UNIT)
        | Ev_framing_2eerror(UNIT)
        | Ev_group_2ecreate(UNIT)
        | Ev_handshake_2eheld(UNIT)
        | Ev_held_2eover(UNIT)
        | Ev_init__ack_2ereceived(UNIT)
        | Ev_init__ack_2etimeout(UNIT)
        | Ev_init__syn_2ereceived(UNIT)
        | Ev_join_2etick(UNIT)
        | Ev_keepalive_2etick(UNIT)
        | Ev_lease_2echeck(UNIT)
        | Ev_link_2eclose(UNIT)
        | Ev_link_2efailing(UNIT)
        | Ev_link_2egone(UNIT)
        | Ev_link_2elost(UNIT)
        | Ev_link_2eopen(UNIT)
        | Ev_link_2eready(UNIT)
        | Ev_link_2etaken(UNIT)
        | Ev_member_2ediscovered(UNIT)
        | Ev_member_2elost(UNIT)
        | Ev_member_2erecycle(UNIT)
        | Ev_member_2erejoined(UNIT)
        | Ev_multicast_2estop(UNIT)
        | Ev_open_2etimeout(UNIT)
        | Ev_open__ack_2ereceived(UNIT)
        | Ev_open__ack_2etimeout(UNIT)
        | Ev_open__syn_2ereceived(UNIT)
        | Ev_peer_2eclose(UNIT)
        | Ev_session_2eclose(UNIT)
        | Ev_tx_2econgestion_2eexhaust(UNIT);
  @typeAlias: call =
          Call_bring__up(UNIT)
        | Call_dial__endpoint(UNIT)
        | Call_emit__peer__lost(UNIT)
        | Call_enable__rx__tx__regions(UNIT)
        | Call_end__session(UNIT)
        | Call_enter__running(UNIT)
        | Call_free__pool__slots(UNIT)
        | Call_give__up__dial(UNIT)
        | Call_init__rx__seq(UNIT)
        | Call_leave__established(UNIT)
        | Call_let__go(UNIT)
        | Call_lose__link(UNIT)
        | Call_open__multicast__link(UNIT)
        | Call_record__established__at(UNIT)
        | Call_release__link(UNIT)
        | Call_release__multicast__link(UNIT)
        | Call_send__close__frame__with__reason({reason: Int})
        | Call_send__init__ack__with__cookie(UNIT)
        | Call_send__init__syn(UNIT)
        | Call_send__join(UNIT)
        | Call_send__keep__alive(UNIT)
        | Call_send__open__ack(UNIT)
        | Call_send__open__syn(UNIT)
        | Call_take__link(UNIT);
  @typeAlias: services = Str -> Int;
*)
DocTypes == TRUE

\* Whether every lane writes the document's variables in the saved form
\* after each step, which a run trace of it says (docs/adr/0156, D17).
\* @type: Bool;
DocDataSaved == TRUE

(*
  @typeAlias: fconf = {s_Idle: Bool, s_Dialing: Bool, s_Opening: Bool,
                       s_SentInitSyn: Bool, s_GotInitAck: Bool,
                       s_Accepting: Bool, s_AwaitingInitSyn: Bool,
                       s_SentInitAck: Bool, s_Established: Bool,
                       s_Closing: Bool, s_Released: Bool, s_Departing: Bool,
                       s_Backoff: Bool, s_Held: Bool, s_GroupOpening: Bool,
                       s_GroupRunning: Bool, s_GroupStopped: Bool,
                       s_MemberActive: Bool, s_MemberExpired: Bool,
                       s_Closed: Bool};
  @typeAlias: fhist = Str -> $fconf;
  @typeAlias: fqueue = {len: Int, over: Bool, s1: $event};
  @typeAlias: fdelayed = {len: Int, over: Bool, s1: $pending, s2: $pending};
  @typeAlias: fmachine = {conf: $fconf, hist: $fhist, data: $data,
                          intq: $fqueue, extq: $fqueue, delayed: $fdelayed, armed: $fdelayed,
                          event: $event, phase: Str, calls: Seq($call), cut: Bool,
                          made: Seq($made), inv: Set(Str)};
  @typeAlias: fawaited = {state: Str, events: Seq($event)};
  @typeAlias: fanswer = {intq: Seq($event), extq: Seq($event), wait: Seq($fawaited),
                         services: $services, kept: Bool, cut: Bool};
  @typeAlias: ftold = {exited: Seq(Str), fired: Seq(Int), entered: Seq(Str), called: Seq($call)};
  @typeAlias: fresult = {m: $fmachine, told: $ftold};
  @typeAlias: fselection = {pick: Seq(Int), raise: Seq($event), cut: Bool};
*)
FlatTypes == TRUE

CONSTANTS
    \* the <scxml> element, which is no state
    \* @type: Str;
    Root,
    \* the events that may come from outside
    \* @type: Set($event);
    Outside

VARIABLES
    \* the active states, a flag of each state of FlatStates
    \* @type: $fconf;
    active,
    \* the states each history holds, a record of such flags a history
    \* @type: $fhist;
    recorded,
    \* @type: $data;
    datamodel,
    \* @type: $fqueue;
    internalQueue,
    \* @type: $fqueue;
    externalQueue,
    \* @type: $fdelayed;
    delayed,
    \* @type: $event;
    currentEvent,
    \* @type: Str;
    phase,
    \* @type: $ftold;
    told,
    \* @type: Int;
    arrived,
    \* @type: Str;
    outcome,
    \* the states left to invoke once the macrostep is done
    \* @type: Set(Str);
    invoking,
    \* the state of the seams the document calls
    \* @type: $services;
    services,
    \* the completions of the calls that wait, each with the state that made
    \* its call
    \* @type: Seq($fawaited);
    awaited

vars == <<active, recorded, datamodel, internalQueue, externalQueue, delayed,
          currentEvent, phase, told, arrived, outcome, invoking, services, awaited>>

\* The states a configuration may hold, and the histories.
\* @type: Set(Str);
FlatStates == {"Idle", "Dialing", "Opening", "SentInitSyn", "GotInitAck", "Accepting", "AwaitingInitSyn", "SentInitAck", "Established", "Closing", "Released", "Departing", "Backoff", "Held", "GroupOpening", "GroupRunning", "GroupStopped", "MemberActive", "MemberExpired", "Closed"}

\* @type: Set(Str);
FlatHistories == {}

\* The configuration no state of which is active.
\* @type: $fconf;
Inactive == [s_Idle |-> FALSE, s_Dialing |-> FALSE, s_Opening |-> FALSE,
             s_SentInitSyn |-> FALSE, s_GotInitAck |-> FALSE,
             s_Accepting |-> FALSE, s_AwaitingInitSyn |-> FALSE,
             s_SentInitAck |-> FALSE, s_Established |-> FALSE,
             s_Closing |-> FALSE, s_Released |-> FALSE, s_Departing |-> FALSE,
             s_Backoff |-> FALSE, s_Held |-> FALSE, s_GroupOpening |-> FALSE,
             s_GroupRunning |-> FALSE, s_GroupStopped |-> FALSE,
             s_MemberActive |-> FALSE, s_MemberExpired |-> FALSE,
             s_Closed |-> FALSE]

\* The history values of no history that has recorded.
\* @type: $fhist;
UnrecordedHistories == [h \in FlatHistories |-> Inactive]

\* The set of the states the configuration c holds.
\* @type: $fconf => Set(Str);
ConfSet(c) ==
    (IF c.s_Idle THEN {"Idle"} ELSE {})
    \cup (IF c.s_Dialing THEN {"Dialing"} ELSE {})
    \cup (IF c.s_Opening THEN {"Opening"} ELSE {})
    \cup (IF c.s_SentInitSyn THEN {"SentInitSyn"} ELSE {})
    \cup (IF c.s_GotInitAck THEN {"GotInitAck"} ELSE {})
    \cup (IF c.s_Accepting THEN {"Accepting"} ELSE {})
    \cup (IF c.s_AwaitingInitSyn THEN {"AwaitingInitSyn"} ELSE {})
    \cup (IF c.s_SentInitAck THEN {"SentInitAck"} ELSE {})
    \cup (IF c.s_Established THEN {"Established"} ELSE {})
    \cup (IF c.s_Closing THEN {"Closing"} ELSE {})
    \cup (IF c.s_Released THEN {"Released"} ELSE {})
    \cup (IF c.s_Departing THEN {"Departing"} ELSE {})
    \cup (IF c.s_Backoff THEN {"Backoff"} ELSE {})
    \cup (IF c.s_Held THEN {"Held"} ELSE {})
    \cup (IF c.s_GroupOpening THEN {"GroupOpening"} ELSE {})
    \cup (IF c.s_GroupRunning THEN {"GroupRunning"} ELSE {})
    \cup (IF c.s_GroupStopped THEN {"GroupStopped"} ELSE {})
    \cup (IF c.s_MemberActive THEN {"MemberActive"} ELSE {})
    \cup (IF c.s_MemberExpired THEN {"MemberExpired"} ELSE {})
    \cup (IF c.s_Closed THEN {"Closed"} ELSE {})

\* The configuration that holds the states of the set states, as
\* the document's conditions and blocks read it.
\* @type: Set(Str) => $fconf;
ConfRecord(states) == [s_Idle |-> "Idle" \in states,
                       s_Dialing |-> "Dialing" \in states,
                       s_Opening |-> "Opening" \in states,
                       s_SentInitSyn |-> "SentInitSyn" \in states,
                       s_GotInitAck |-> "GotInitAck" \in states,
                       s_Accepting |-> "Accepting" \in states,
                       s_AwaitingInitSyn |-> "AwaitingInitSyn" \in states,
                       s_SentInitAck |-> "SentInitAck" \in states,
                       s_Established |-> "Established" \in states,
                       s_Closing |-> "Closing" \in states,
                       s_Released |-> "Released" \in states,
                       s_Departing |-> "Departing" \in states,
                       s_Backoff |-> "Backoff" \in states,
                       s_Held |-> "Held" \in states,
                       s_GroupOpening |-> "GroupOpening" \in states,
                       s_GroupRunning |-> "GroupRunning" \in states,
                       s_GroupStopped |-> "GroupStopped" \in states,
                       s_MemberActive |-> "MemberActive" \in states,
                       s_MemberExpired |-> "MemberExpired" \in states,
                       s_Closed |-> "Closed" \in states]

\* The history values h as the function of each history to the set
\* it holds.
\* @type: $fhist => (Str -> Set(Str));
HistSets(h) == [x \in FlatHistories |-> {}]

\* The refinement mapping to AppendixD.tla's variables: the
\* configuration and the history values as the sets their records
\* stand for. Each queue is mapped where the document's module
\* instantiates AppendixD.tla, by the sequence its slots hold.
\* @type: Set(Str);
configuration == ConfSet(active)

\* @type: Str -> Set(Str);
historyValue == HistSets(recorded)

\* AppendixD.tla's NoAnswer.
\* @type: $services => $fanswer;
NoAnswer(sv) == [intq |-> <<>>, extq |-> <<>>, wait |-> <<>>, services |-> sv, kept |-> TRUE, cut |-> FALSE]

\* AppendixD.tla's AnswerAfter.
\* @type: ($fanswer, $fanswer) => $fanswer;
AnswerAfter(a, b) ==
    [intq |-> a.intq \o b.intq, extq |-> a.extq \o b.extq, wait |-> a.wait \o b.wait,
     services |-> b.services, kept |-> a.kept /\ b.kept, cut |-> a.cut \/ b.cut]

\* @type: Set(Str);
DocStates == {"Idle", "Dialing", "Opening", "SentInitSyn", "GotInitAck",
              "Accepting", "AwaitingInitSyn", "SentInitAck", "Established",
              "Closing", "Released", "Departing", "Backoff", "Held",
              "GroupOpening", "GroupRunning", "GroupStopped", "MemberActive",
              "MemberExpired", "Closed"}

\* @type: Seq(Str);
DocOrder == <<"Idle", "Dialing", "Opening", "SentInitSyn", "GotInitAck",
              "Accepting", "AwaitingInitSyn", "SentInitAck", "Established",
              "Closing", "Released", "Departing", "Backoff", "Held",
              "GroupOpening", "GroupRunning", "GroupStopped", "MemberActive",
              "MemberExpired", "Closed">>

\* @type: Str -> Str;
DocKind == [s \in DocStates |->
    CASE s = "Closed" -> "final"
      [] OTHER -> "state"]

\* @type: Str -> Str;
DocParent == [s \in DocStates |->
    CASE s \in {"SentInitSyn", "GotInitAck"} -> "Opening"
      [] s \in {"AwaitingInitSyn", "SentInitAck"} -> "Accepting"
      [] OTHER -> Root]

\* @type: Str -> Str;
DocHistoryType == [h \in {} |-> "shallow"]

\* @type: Seq($row);
DocTransitions == <<
    Transition("Idle", {<<"link", "open">>}, NoCond, <<"Dialing">>, NoContent),
    Transition("Idle", {<<"link", "taken">>}, NoCond, <<"Accepting">>, NoContent),
    Transition("Idle", {<<"group", "create">>}, NoCond, <<"GroupOpening">>, NoContent),
    Transition("Idle", {<<"member", "discovered">>}, NoCond, <<"MemberActive">>, NoContent),
    Transition("Idle", {<<"dial", "ended">>}, NoCond, <<"Closed">>, "states.Idle.transitions[4]"),
    Transition("Idle", {<<"link", "close">>}, NoCond, <<"Closed">>, NoContent),
    Transition("Dialing", {<<"dial", "made">>}, NoCond, <<"Opening">>, NoContent),
    Transition("Dialing", {<<"dial", "timeout">>}, NoCond, <<>>, "states.Dialing.transitions[1]"),
    Transition("Dialing", {<<"dial", "next">>}, NoCond, <<"Dialing">>, NoContent),
    Transition("Dialing", {<<"dial", "exhausted">>}, NoCond, <<"Backoff">>, NoContent),
    Transition("Dialing", {<<"dial", "ended">>}, NoCond, <<"Closed">>, "states.Dialing.transitions[4]"),
    Transition("Dialing", {<<"dial", "gone">>}, NoCond, <<"Closed">>, NoContent),
    Transition("Dialing", {<<"link", "close">>}, NoCond, <<"Closed">>, "states.Dialing.transitions[6]"),
    Transition("Opening", {<<"open", "timeout">>}, NoCond, <<"Closing">>, "states.Opening.transitions[0]"),
    Transition("Opening", {<<"framing", "error">>}, NoCond, <<"Closing">>, "states.Opening.transitions[1]"),
    Transition("Opening", {<<"establishment", "ext_rejected">>}, NoCond, <<"Closing">>, "states.Opening.transitions[2]"),
    Transition("Opening", {<<"handshake", "held">>}, NoCond, <<"Held">>, "states.Opening.transitions[3]"),
    Transition("Opening", {<<"peer", "close">>}, NoCond, <<"Released">>, NoContent),
    Transition("Opening", {<<"link", "lost">>}, NoCond, <<"Released">>, NoContent),
    Transition("Opening", {<<"link", "close">>}, NoCond, <<"Closed">>, "states.Opening.transitions[6]"),
    Transition("SentInitSyn", {<<"init_ack", "received">>}, NoCond, <<"GotInitAck">>, NoContent),
    Transition("SentInitSyn", {<<"init_ack", "timeout">>}, NoCond, <<"Closing">>, "states.SentInitSyn.transitions[1]"),
    Transition("GotInitAck", {<<"open_ack", "received">>}, NoCond, <<"Established">>, NoContent),
    Transition("GotInitAck", {<<"open_ack", "timeout">>}, NoCond, <<"Closing">>, "states.GotInitAck.transitions[1]"),
    Transition("Accepting", {<<"accepting", "inactivity_timeout">>}, NoCond, <<"Released">>, NoContent),
    Transition("Accepting", {<<"framing", "error">>}, NoCond, <<"Closing">>, "states.Accepting.transitions[1]"),
    Transition("Accepting", {<<"establishment", "ext_rejected">>}, NoCond, <<"Closing">>, "states.Accepting.transitions[2]"),
    Transition("Accepting", {<<"peer", "close">>}, NoCond, <<"Released">>, NoContent),
    Transition("Accepting", {<<"link", "lost">>}, NoCond, <<"Released">>, NoContent),
    Transition("Accepting", {<<"link", "close">>}, NoCond, <<"Closed">>, "states.Accepting.transitions[5]"),
    Transition("AwaitingInitSyn", {<<"init_syn", "received">>}, NoCond, <<"SentInitAck">>, NoContent),
    Transition("SentInitAck", {<<"open_syn", "received">>}, NoCond, <<"Established">>, "states.SentInitAck.transitions[0]"),
    Transition("SentInitAck", {<<"admission", "to_self">>}, NoCond, <<"Closing">>, "states.SentInitAck.transitions[1]"),
    Transition("SentInitAck", {<<"admission", "session_cap">>}, NoCond, <<"Closing">>, "states.SentInitAck.transitions[2]"),
    Transition("SentInitAck", {<<"admission", "link_cap">>}, NoCond, <<"Closing">>, "states.SentInitAck.transitions[3]"),
    Transition("SentInitAck", {<<"admission", "auth_refused">>}, NoCond, <<"Closing">>, "states.SentInitAck.transitions[4]"),
    InternalTransition("Established", {<<"lease", "check">>}, "heard_ms !== armed_heard_ms", <<>>, "states.Established.transitions[0]"),
    Transition("Established", {<<"lease", "check">>}, NoCond, <<"Closing">>, "states.Established.transitions[1]"),
    Transition("Established", {<<"lease", "check">>}, NoCond, <<"Departing">>, "states.Established.transitions[2]"),
    Transition("Established", {<<"lease", "check">>}, NoCond, <<"Released">>, "states.Established.transitions[3]"),
    InternalTransition("Established", {<<"keepalive", "tick">>}, "sent_ms !== armed_sent_ms", <<>>, "states.Established.transitions[4]"),
    InternalTransition("Established", {<<"keepalive", "tick">>}, NoCond, <<>>, "states.Established.transitions[5]"),
    Transition("Established", {<<"session", "close">>}, NoCond, <<"Closing">>, "states.Established.transitions[6]"),
    Transition("Established", {<<"framing", "error">>}, NoCond, <<"Closing">>, "states.Established.transitions[7]"),
    Transition("Established", {<<"tx", "congestion", "exhaust">>}, NoCond, <<"Released">>, NoContent),
    Transition("Established", {<<"peer", "close">>}, NoCond, <<"Released">>, NoContent),
    Transition("Established", {<<"link", "failing">>}, NoCond, <<"Closing">>, "states.Established.transitions[10]"),
    Transition("Established", {<<"link", "failing">>}, NoCond, <<"Departing">>, "states.Established.transitions[11]"),
    Transition("Established", {<<"link", "failing">>}, NoCond, <<"Released">>, "states.Established.transitions[12]"),
    Transition("Established", {<<"link", "lost">>}, NoCond, <<"Departing">>, "states.Established.transitions[13]"),
    Transition("Established", {<<"link", "lost">>}, NoCond, <<"Released">>, "states.Established.transitions[14]"),
    Transition("Established", {<<"link", "close">>}, NoCond, <<"Closing">>, "states.Established.transitions[15]"),
    Transition("Closing", {<<"closing", "timeout">>}, NoCond, <<"Released">>, NoContent),
    Transition("Closing", {<<"link", "lost">>}, NoCond, <<"Released">>, NoContent),
    Transition("Released", {<<"dial", "next">>}, NoCond, <<"Dialing">>, NoContent),
    Transition("Released", {<<"dial", "exhausted">>}, NoCond, <<"Backoff">>, NoContent),
    Transition("Released", {<<"dial", "ended">>}, NoCond, <<"Closed">>, "states.Released.transitions[2]"),
    Transition("Released", {<<"link", "gone">>}, NoCond, <<"Closed">>, NoContent),
    Transition("Released", {<<"link", "close">>}, NoCond, <<"Closed">>, NoContent),
    Transition("Departing", {<<"departure", "told">>}, NoCond, <<"Dialing">>, NoContent),
    Transition("Departing", {<<"link", "close">>}, NoCond, <<"Closed">>, NoContent),
    Transition("Backoff", {<<"backoff", "over">>}, NoCond, <<"Dialing">>, NoContent),
    Transition("Backoff", {<<"link", "close">>}, NoCond, <<"Closed">>, NoContent),
    Transition("Held", {<<"held", "over">>}, NoCond, <<"Dialing">>, NoContent),
    Transition("Held", {<<"link", "close">>}, NoCond, <<"Closed">>, NoContent),
    Transition("GroupOpening", {<<"link", "ready">>}, NoCond, <<"GroupRunning">>, NoContent),
    Transition("GroupOpening", {<<"link", "lost">>}, NoCond, <<"GroupStopped">>, NoContent),
    InternalTransition("GroupRunning", {<<"join", "tick">>}, NoCond, <<>>, "states.GroupRunning.transitions[0]"),
    Transition("GroupRunning", {<<"multicast", "stop">>}, NoCond, <<"GroupStopped">>, NoContent),
    Transition("GroupRunning", {<<"link", "lost">>}, NoCond, <<"GroupStopped">>, NoContent),
    Transition("GroupStopped", {<<"link", "close">>}, NoCond, <<"Closed">>, NoContent),
    InternalTransition("MemberActive", {<<"lease", "check">>}, "heard_ms !== armed_heard_ms", <<>>, "states.MemberActive.transitions[0]"),
    Transition("MemberActive", {<<"lease", "check">>}, NoCond, <<"MemberExpired">>, NoContent),
    Transition("MemberActive", {<<"member", "rejoined">>}, NoCond, <<"MemberActive">>, NoContent),
    Transition("MemberActive", {<<"member", "lost">>}, NoCond, <<"MemberExpired">>, NoContent),
    Transition("MemberExpired", {<<"member", "recycle">>}, NoCond, <<"Idle">>, NoContent),
    Initial("Opening", <<"SentInitSyn">>, NoContent),
    Initial("Accepting", <<"AwaitingInitSyn">>, NoContent),
    Initial(Root, <<"Idle">>, NoContent)
>>

\* @type: Str -> Seq(Str);
DocOnEntry == [s \in DocStates |->
    CASE s = "Dialing" -> <<"onentry Dialing">>
      [] s = "Opening" -> <<"onentry Opening">>
      [] s = "SentInitSyn" -> <<"onentry SentInitSyn">>
      [] s = "GotInitAck" -> <<"onentry GotInitAck">>
      [] s = "Accepting" -> <<"onentry Accepting">>
      [] s = "AwaitingInitSyn" -> <<"onentry AwaitingInitSyn">>
      [] s = "SentInitAck" -> <<"onentry SentInitAck">>
      [] s = "Established" -> <<"onentry Established">>
      [] s = "Closing" -> <<"onentry Closing">>
      [] s = "Released" -> <<"onentry Released">>
      [] s = "Departing" -> <<"onentry Departing">>
      [] s = "Backoff" -> <<"onentry Backoff">>
      [] s = "GroupOpening" -> <<"onentry GroupOpening">>
      [] s = "GroupRunning" -> <<"onentry GroupRunning">>
      [] s = "GroupStopped" -> <<"onentry GroupStopped">>
      [] s = "MemberActive" -> <<"onentry MemberActive">>
      [] s = "MemberExpired" -> <<"onentry MemberExpired">>
      [] OTHER -> <<>>]

\* @type: Str -> Seq(Str);
DocOnExit == [s \in DocStates |->
    CASE s = "Dialing" -> <<"onexit Dialing">>
      [] s = "Opening" -> <<"onexit Opening">>
      [] s = "SentInitSyn" -> <<"onexit SentInitSyn">>
      [] s = "GotInitAck" -> <<"onexit GotInitAck">>
      [] s = "Accepting" -> <<"onexit Accepting">>
      [] s = "AwaitingInitSyn" -> <<"onexit AwaitingInitSyn">>
      [] s = "SentInitAck" -> <<"onexit SentInitAck">>
      [] s = "Established" -> <<"onexit Established">>
      [] s = "Closing" -> <<"onexit Closing">>
      [] s = "Backoff" -> <<"onexit Backoff">>
      [] s = "GroupRunning" -> <<"onexit GroupRunning">>
      [] s = "MemberActive" -> <<"onexit MemberActive">>
      [] OTHER -> <<>>]

\* @type: $data;
DocData0 == [heard_ms |-> 0, sent_ms |-> 0, armed_heard_ms |-> 0, armed_sent_ms |-> 0, dial_ms |-> 0, open_bound_ms |-> 0, init_ack_step_ms |-> 0, open_ack_step_ms |-> 0, accept_bound_ms |-> 0, init_syn_step_ms |-> 0, open_syn_step_ms |-> 0, closing_ms |-> 0, backoff_ms |-> 0, lease_ms |-> 0, keepalive_ms |-> 0, join_interval_ms |-> 0, close_reason |-> 0]

\* @type: Str;
DocBindData == "datamodel"

\* @type: (Bool, $data) => Set($data);
DocSample(start, d) == {d}

\* @type: $data => Bool;
DocDataOK(d) == InWidth("uint64", d.heard_ms) /\ InWidth("uint64", d.sent_ms) /\ InWidth("uint64", d.armed_heard_ms) /\ InWidth("uint64", d.armed_sent_ms) /\ InWidth("uint64", d.dial_ms) /\ InWidth("uint64", d.open_bound_ms) /\ InWidth("uint64", d.init_ack_step_ms) /\ InWidth("uint64", d.open_ack_step_ms) /\ InWidth("uint64", d.accept_bound_ms) /\ InWidth("uint64", d.init_syn_step_ms) /\ InWidth("uint64", d.open_syn_step_ms) /\ InWidth("uint64", d.closing_ms) /\ InWidth("uint64", d.backoff_ms) /\ InWidth("uint64", d.lease_ms) /\ InWidth("uint64", d.keepalive_ms) /\ InWidth("uint64", d.join_interval_ms) /\ InWidth("uint8", d.close_reason)

\* @type: Set(Str);
DocEventTags == {"Ev_", "Ev_accepting_2einactivity__timeout",
                 "Ev_admission_2eauth__refused", "Ev_admission_2elink__cap",
                 "Ev_admission_2esession__cap", "Ev_admission_2eto__self",
                 "Ev_backoff_2eover", "Ev_closing_2etimeout",
                 "Ev_departure_2etold", "Ev_dial_2eended",
                 "Ev_dial_2eexhausted", "Ev_dial_2egone", "Ev_dial_2emade",
                 "Ev_dial_2enext", "Ev_dial_2etimeout",
                 "Ev_done_2estate_2eAccepting",
                 "Ev_done_2estate_2eAwaitingInitSyn",
                 "Ev_done_2estate_2eBackoff", "Ev_done_2estate_2eClosed",
                 "Ev_done_2estate_2eClosing", "Ev_done_2estate_2eDeparting",
                 "Ev_done_2estate_2eDialing", "Ev_done_2estate_2eEstablished",
                 "Ev_done_2estate_2eGotInitAck",
                 "Ev_done_2estate_2eGroupOpening",
                 "Ev_done_2estate_2eGroupRunning",
                 "Ev_done_2estate_2eGroupStopped", "Ev_done_2estate_2eHeld",
                 "Ev_done_2estate_2eIdle", "Ev_done_2estate_2eMemberActive",
                 "Ev_done_2estate_2eMemberExpired",
                 "Ev_done_2estate_2eOpening", "Ev_done_2estate_2eReleased",
                 "Ev_done_2estate_2eSentInitAck",
                 "Ev_done_2estate_2eSentInitSyn", "Ev_error_2eexecution",
                 "Ev_establishment_2eext__rejected", "Ev_framing_2eerror",
                 "Ev_group_2ecreate", "Ev_handshake_2eheld", "Ev_held_2eover",
                 "Ev_init__ack_2ereceived", "Ev_init__ack_2etimeout",
                 "Ev_init__syn_2ereceived", "Ev_join_2etick",
                 "Ev_keepalive_2etick", "Ev_lease_2echeck", "Ev_link_2eclose",
                 "Ev_link_2efailing", "Ev_link_2egone", "Ev_link_2elost",
                 "Ev_link_2eopen", "Ev_link_2eready", "Ev_link_2etaken",
                 "Ev_member_2ediscovered", "Ev_member_2elost",
                 "Ev_member_2erecycle", "Ev_member_2erejoined",
                 "Ev_multicast_2estop", "Ev_open_2etimeout",
                 "Ev_open__ack_2ereceived", "Ev_open__ack_2etimeout",
                 "Ev_open__syn_2ereceived", "Ev_peer_2eclose",
                 "Ev_session_2eclose", "Ev_tx_2econgestion_2eexhaust"}

\* @type: Str -> Seq(Str);
DocEventName == [t \in DocEventTags |->
    CASE t = "Ev_accepting_2einactivity__timeout" -> <<"accepting", "inactivity_timeout">>
      [] t = "Ev_admission_2eauth__refused" -> <<"admission", "auth_refused">>
      [] t = "Ev_admission_2elink__cap" -> <<"admission", "link_cap">>
      [] t = "Ev_admission_2esession__cap" -> <<"admission", "session_cap">>
      [] t = "Ev_admission_2eto__self" -> <<"admission", "to_self">>
      [] t = "Ev_backoff_2eover" -> <<"backoff", "over">>
      [] t = "Ev_closing_2etimeout" -> <<"closing", "timeout">>
      [] t = "Ev_departure_2etold" -> <<"departure", "told">>
      [] t = "Ev_dial_2eended" -> <<"dial", "ended">>
      [] t = "Ev_dial_2eexhausted" -> <<"dial", "exhausted">>
      [] t = "Ev_dial_2egone" -> <<"dial", "gone">>
      [] t = "Ev_dial_2emade" -> <<"dial", "made">>
      [] t = "Ev_dial_2enext" -> <<"dial", "next">>
      [] t = "Ev_dial_2etimeout" -> <<"dial", "timeout">>
      [] t = "Ev_done_2estate_2eAccepting" -> <<"done", "state", "Accepting">>
      [] t = "Ev_done_2estate_2eAwaitingInitSyn" -> <<"done", "state", "AwaitingInitSyn">>
      [] t = "Ev_done_2estate_2eBackoff" -> <<"done", "state", "Backoff">>
      [] t = "Ev_done_2estate_2eClosed" -> <<"done", "state", "Closed">>
      [] t = "Ev_done_2estate_2eClosing" -> <<"done", "state", "Closing">>
      [] t = "Ev_done_2estate_2eDeparting" -> <<"done", "state", "Departing">>
      [] t = "Ev_done_2estate_2eDialing" -> <<"done", "state", "Dialing">>
      [] t = "Ev_done_2estate_2eEstablished" -> <<"done", "state", "Established">>
      [] t = "Ev_done_2estate_2eGotInitAck" -> <<"done", "state", "GotInitAck">>
      [] t = "Ev_done_2estate_2eGroupOpening" -> <<"done", "state", "GroupOpening">>
      [] t = "Ev_done_2estate_2eGroupRunning" -> <<"done", "state", "GroupRunning">>
      [] t = "Ev_done_2estate_2eGroupStopped" -> <<"done", "state", "GroupStopped">>
      [] t = "Ev_done_2estate_2eHeld" -> <<"done", "state", "Held">>
      [] t = "Ev_done_2estate_2eIdle" -> <<"done", "state", "Idle">>
      [] t = "Ev_done_2estate_2eMemberActive" -> <<"done", "state", "MemberActive">>
      [] t = "Ev_done_2estate_2eMemberExpired" -> <<"done", "state", "MemberExpired">>
      [] t = "Ev_done_2estate_2eOpening" -> <<"done", "state", "Opening">>
      [] t = "Ev_done_2estate_2eReleased" -> <<"done", "state", "Released">>
      [] t = "Ev_done_2estate_2eSentInitAck" -> <<"done", "state", "SentInitAck">>
      [] t = "Ev_done_2estate_2eSentInitSyn" -> <<"done", "state", "SentInitSyn">>
      [] t = "Ev_error_2eexecution" -> <<"error", "execution">>
      [] t = "Ev_establishment_2eext__rejected" -> <<"establishment", "ext_rejected">>
      [] t = "Ev_framing_2eerror" -> <<"framing", "error">>
      [] t = "Ev_group_2ecreate" -> <<"group", "create">>
      [] t = "Ev_handshake_2eheld" -> <<"handshake", "held">>
      [] t = "Ev_held_2eover" -> <<"held", "over">>
      [] t = "Ev_init__ack_2ereceived" -> <<"init_ack", "received">>
      [] t = "Ev_init__ack_2etimeout" -> <<"init_ack", "timeout">>
      [] t = "Ev_init__syn_2ereceived" -> <<"init_syn", "received">>
      [] t = "Ev_join_2etick" -> <<"join", "tick">>
      [] t = "Ev_keepalive_2etick" -> <<"keepalive", "tick">>
      [] t = "Ev_lease_2echeck" -> <<"lease", "check">>
      [] t = "Ev_link_2eclose" -> <<"link", "close">>
      [] t = "Ev_link_2efailing" -> <<"link", "failing">>
      [] t = "Ev_link_2egone" -> <<"link", "gone">>
      [] t = "Ev_link_2elost" -> <<"link", "lost">>
      [] t = "Ev_link_2eopen" -> <<"link", "open">>
      [] t = "Ev_link_2eready" -> <<"link", "ready">>
      [] t = "Ev_link_2etaken" -> <<"link", "taken">>
      [] t = "Ev_member_2ediscovered" -> <<"member", "discovered">>
      [] t = "Ev_member_2elost" -> <<"member", "lost">>
      [] t = "Ev_member_2erecycle" -> <<"member", "recycle">>
      [] t = "Ev_member_2erejoined" -> <<"member", "rejoined">>
      [] t = "Ev_multicast_2estop" -> <<"multicast", "stop">>
      [] t = "Ev_open_2etimeout" -> <<"open", "timeout">>
      [] t = "Ev_open__ack_2ereceived" -> <<"open_ack", "received">>
      [] t = "Ev_open__ack_2etimeout" -> <<"open_ack", "timeout">>
      [] t = "Ev_open__syn_2ereceived" -> <<"open_syn", "received">>
      [] t = "Ev_peer_2eclose" -> <<"peer", "close">>
      [] t = "Ev_session_2eclose" -> <<"session", "close">>
      [] t = "Ev_tx_2econgestion_2eexhaust" -> <<"tx", "congestion", "exhaust">>
      [] OTHER -> <<>>]

\* @type: $event;
DocNoEvent == Variant("Ev_", UNIT)

\* @type: Str -> $event;
DocDone == [s \in DocStates |->
    CASE s = "Idle" -> Variant("Ev_done_2estate_2eIdle", UNIT)
      [] s = "Dialing" -> Variant("Ev_done_2estate_2eDialing", UNIT)
      [] s = "Opening" -> Variant("Ev_done_2estate_2eOpening", UNIT)
      [] s = "SentInitSyn" -> Variant("Ev_done_2estate_2eSentInitSyn", UNIT)
      [] s = "GotInitAck" -> Variant("Ev_done_2estate_2eGotInitAck", UNIT)
      [] s = "Accepting" -> Variant("Ev_done_2estate_2eAccepting", UNIT)
      [] s = "AwaitingInitSyn" -> Variant("Ev_done_2estate_2eAwaitingInitSyn", UNIT)
      [] s = "SentInitAck" -> Variant("Ev_done_2estate_2eSentInitAck", UNIT)
      [] s = "Established" -> Variant("Ev_done_2estate_2eEstablished", UNIT)
      [] s = "Closing" -> Variant("Ev_done_2estate_2eClosing", UNIT)
      [] s = "Released" -> Variant("Ev_done_2estate_2eReleased", UNIT)
      [] s = "Departing" -> Variant("Ev_done_2estate_2eDeparting", UNIT)
      [] s = "Backoff" -> Variant("Ev_done_2estate_2eBackoff", UNIT)
      [] s = "Held" -> Variant("Ev_done_2estate_2eHeld", UNIT)
      [] s = "GroupOpening" -> Variant("Ev_done_2estate_2eGroupOpening", UNIT)
      [] s = "GroupRunning" -> Variant("Ev_done_2estate_2eGroupRunning", UNIT)
      [] s = "GroupStopped" -> Variant("Ev_done_2estate_2eGroupStopped", UNIT)
      [] s = "MemberActive" -> Variant("Ev_done_2estate_2eMemberActive", UNIT)
      [] s = "MemberExpired" -> Variant("Ev_done_2estate_2eMemberExpired", UNIT)
      [] s = "Closed" -> Variant("Ev_done_2estate_2eClosed", UNIT)
      [] OTHER -> DocNoEvent]

\* @type: Str -> Set(Str);
DocTakers == [t \in {} |-> {}]

\* @type: $event => Bool;
DocEventOK(e) == VariantTag(e) \in DocEventTags

\* @type: $call => Bool;
DocCallOK(c) == VariantTag(c) \in {"Call_bring__up", "Call_dial__endpoint", "Call_emit__peer__lost", "Call_enable__rx__tx__regions", "Call_end__session", "Call_enter__running", "Call_free__pool__slots", "Call_give__up__dial", "Call_init__rx__seq", "Call_leave__established", "Call_let__go", "Call_lose__link", "Call_open__multicast__link", "Call_record__established__at", "Call_release__link", "Call_release__multicast__link", "Call_send__close__frame__with__reason", "Call_send__init__ack__with__cookie", "Call_send__init__syn", "Call_send__join", "Call_send__keep__alive", "Call_send__open__ack", "Call_send__open__syn", "Call_take__link"}

\* @type: (Str, $data, $event, $fconf) => {holds: Bool, raise: Seq($event), cut: Bool};
DocGuard(cond, data, event, conf) ==
    CASE cond = "heard_ms !== armed_heard_ms" -> Holds((data.heard_ms # data.armed_heard_ms))
      [] cond = "sent_ms !== armed_sent_ms" -> Holds((data.sent_ms # data.armed_sent_ms))
      [] OTHER -> Holds(FALSE)

\* @type: (Str, $data, $event, $fconf, Seq($pending)) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool};
DocExecute(block, data, event, conf, pending) ==
    CASE block = "datamodel" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen16Step(DocThen16) == Unchanged([DocThen16 EXCEPT !.close_reason = 0]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen15Step(DocThen15) == Unchanged([DocThen15 EXCEPT !.join_interval_ms = 2500]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen14Step(DocThen14) == Unchanged([DocThen14 EXCEPT !.keepalive_ms = 2500]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen13Step(DocThen13) == Unchanged([DocThen13 EXCEPT !.lease_ms = 10000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen12Step(DocThen12) == Unchanged([DocThen12 EXCEPT !.backoff_ms = 1000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen11Step(DocThen11) == Unchanged([DocThen11 EXCEPT !.closing_ms = 100]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen10Step(DocThen10) == Unchanged([DocThen10 EXCEPT !.open_syn_step_ms = 1000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen9Step(DocThen9) == Unchanged([DocThen9 EXCEPT !.init_syn_step_ms = 1000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen8Step(DocThen8) == Unchanged([DocThen8 EXCEPT !.accept_bound_ms = 1000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen7Step(DocThen7) == Unchanged([DocThen7 EXCEPT !.open_ack_step_ms = 10000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen6Step(DocThen6) == Unchanged([DocThen6 EXCEPT !.init_ack_step_ms = 10000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen5Step(DocThen5) == Unchanged([DocThen5 EXCEPT !.open_bound_ms = 10000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen4Step(DocThen4) == Unchanged([DocThen4 EXCEPT !.dial_ms = 5000]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen3Step(DocThen3) == Unchanged([DocThen3 EXCEPT !.armed_sent_ms = 0]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen2Step(DocThen2) == Unchanged([DocThen2 EXCEPT !.armed_heard_ms = 0]) IN Then([(LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen1Step(DocThen1) == Unchanged([DocThen1 EXCEPT !.sent_ms = 0]) IN Then([Unchanged([data EXCEPT !.heard_ms = 0]) EXCEPT !.ended = FALSE], DocThen1Step)) EXCEPT !.ended = FALSE], DocThen2Step)) EXCEPT !.ended = FALSE], DocThen3Step)) EXCEPT !.ended = FALSE], DocThen4Step)) EXCEPT !.ended = FALSE], DocThen5Step)) EXCEPT !.ended = FALSE], DocThen6Step)) EXCEPT !.ended = FALSE], DocThen7Step)) EXCEPT !.ended = FALSE], DocThen8Step)) EXCEPT !.ended = FALSE], DocThen9Step)) EXCEPT !.ended = FALSE], DocThen10Step)) EXCEPT !.ended = FALSE], DocThen11Step)) EXCEPT !.ended = FALSE], DocThen12Step)) EXCEPT !.ended = FALSE], DocThen13Step)) EXCEPT !.ended = FALSE], DocThen14Step)) EXCEPT !.ended = FALSE], DocThen15Step)) EXCEPT !.ended = FALSE], DocThen16Step))
      [] block = "states.Idle.transitions[4]" -> Called(data, Variant("Call_end__session", UNIT))
      [] block = "states.Dialing.transitions[1]" -> Called(data, Variant("Call_give__up__dial", UNIT))
      [] block = "states.Dialing.transitions[4]" -> Called(data, Variant("Call_end__session", UNIT))
      [] block = "states.Dialing.transitions[6]" -> Called(data, Variant("Call_let__go", UNIT))
      [] block = "states.Opening.transitions[0]" -> Unchanged([data EXCEPT !.close_reason = 0])
      [] block = "states.Opening.transitions[1]" -> Unchanged([data EXCEPT !.close_reason = 2])
      [] block = "states.Opening.transitions[2]" -> Unchanged([data EXCEPT !.close_reason = 0])
      [] block = "states.Opening.transitions[3]" -> Called(data, Variant("Call_release__link", UNIT))
      [] block = "states.Opening.transitions[6]" -> Called(data, Variant("Call_let__go", UNIT))
      [] block = "states.SentInitSyn.transitions[1]" -> Unchanged([data EXCEPT !.close_reason = 0])
      [] block = "states.GotInitAck.transitions[1]" -> Unchanged([data EXCEPT !.close_reason = 0])
      [] block = "states.Accepting.transitions[1]" -> Unchanged([data EXCEPT !.close_reason = 2])
      [] block = "states.Accepting.transitions[2]" -> Unchanged([data EXCEPT !.close_reason = 0])
      [] block = "states.Accepting.transitions[5]" -> Called(data, Variant("Call_let__go", UNIT))
      [] block = "states.SentInitAck.transitions[0]" -> Called(data, Variant("Call_send__open__ack", UNIT))
      [] block = "states.SentInitAck.transitions[1]" -> Unchanged([data EXCEPT !.close_reason = 7])
      [] block = "states.SentInitAck.transitions[2]" -> Unchanged([data EXCEPT !.close_reason = 2])
      [] block = "states.SentInitAck.transitions[3]" -> Unchanged([data EXCEPT !.close_reason = 4])
      [] block = "states.SentInitAck.transitions[4]" -> Unchanged([data EXCEPT !.close_reason = 0])
      [] block = "states.Established.transitions[0]" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen18Step(DocThen18) == Unchanged([DocThen18 EXCEPT !.armed_heard_ms = DocThen18.heard_ms]) IN Then((LET (* @type: (Int) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocGot17Step(DocGot17) == (IF CountIsTime(DocGot17, <<109, 115>>) THEN SentLater(data, Variant("Ev_lease_2echeck", UNIT), Present(<<108, 101, 97, 115, 101>>), DecimalText(DocGot17) \o <<109, 115>>) ELSE Failed(data, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Computed(data, Sub("uint64", data.heard_ms, data.armed_heard_ms), DocGot17Step, <<Variant("Ev_error_2eexecution", UNIT)>>)), DocThen18Step))
      [] block = "states.Established.transitions[1]" -> Unchanged([data EXCEPT !.close_reason = 5])
      [] block = "states.Established.transitions[2]" -> Called(data, Variant("Call_lose__link", UNIT))
      [] block = "states.Established.transitions[3]" -> Called(data, Variant("Call_lose__link", UNIT))
      [] block = "states.Established.transitions[4]" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen20Step(DocThen20) == Unchanged([DocThen20 EXCEPT !.armed_sent_ms = DocThen20.sent_ms]) IN Then((LET (* @type: (Int) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocGot19Step(DocGot19) == (IF CountIsTime(DocGot19, <<109, 115>>) THEN SentLater(data, Variant("Ev_keepalive_2etick", UNIT), Present(<<107, 101, 101, 112, 97, 108, 105, 118, 101>>), DecimalText(DocGot19) \o <<109, 115>>) ELSE Failed(data, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Computed(data, Sub("uint64", data.sent_ms, data.armed_sent_ms), DocGot19Step, <<Variant("Ev_error_2eexecution", UNIT)>>)), DocThen20Step))
      [] block = "states.Established.transitions[5]" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen21Step(DocThen21) == (IF CountIsTime(DocThen21.keepalive_ms, <<109, 115>>) THEN SentLater(DocThen21, Variant("Ev_keepalive_2etick", UNIT), Present(<<107, 101, 101, 112, 97, 108, 105, 118, 101>>), DecimalText(DocThen21.keepalive_ms) \o <<109, 115>>) ELSE Failed(DocThen21, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then(Called(data, Variant("Call_send__keep__alive", UNIT)), DocThen21Step))
      [] block = "states.Established.transitions[6]" -> Unchanged([data EXCEPT !.close_reason = 0])
      [] block = "states.Established.transitions[7]" -> Unchanged([data EXCEPT !.close_reason = 2])
      [] block = "states.Established.transitions[10]" -> Unchanged([data EXCEPT !.close_reason = 5])
      [] block = "states.Established.transitions[11]" -> Called(data, Variant("Call_lose__link", UNIT))
      [] block = "states.Established.transitions[12]" -> Called(data, Variant("Call_lose__link", UNIT))
      [] block = "states.Established.transitions[13]" -> Called(data, Variant("Call_lose__link", UNIT))
      [] block = "states.Established.transitions[14]" -> Called(data, Variant("Call_lose__link", UNIT))
      [] block = "states.Established.transitions[15]" -> Unchanged([data EXCEPT !.close_reason = 0])
      [] block = "states.Released.transitions[2]" -> Called(data, Variant("Call_end__session", UNIT))
      [] block = "states.GroupRunning.transitions[0]" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen22Step(DocThen22) == (IF CountIsTime(DocThen22.join_interval_ms, <<109, 115>>) THEN SentLater(DocThen22, Variant("Ev_join_2etick", UNIT), Present(<<98, 101, 97, 99, 111, 110>>), DecimalText(DocThen22.join_interval_ms) \o <<109, 115>>) ELSE Failed(DocThen22, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then(Called(data, Variant("Call_send__join", UNIT)), DocThen22Step))
      [] block = "states.MemberActive.transitions[0]" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen24Step(DocThen24) == Unchanged([DocThen24 EXCEPT !.armed_heard_ms = DocThen24.heard_ms]) IN Then((LET (* @type: (Int) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocGot23Step(DocGot23) == (IF CountIsTime(DocGot23, <<109, 115>>) THEN SentLater(data, Variant("Ev_lease_2echeck", UNIT), Present(<<108, 101, 97, 115, 101>>), DecimalText(DocGot23) \o <<109, 115>>) ELSE Failed(data, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Computed(data, Sub("uint64", data.heard_ms, data.armed_heard_ms), DocGot23Step, <<Variant("Ev_error_2eexecution", UNIT)>>)), DocThen24Step))
      [] block = "onentry Dialing" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen25Step(DocThen25) == (IF CountIsTime(DocThen25.dial_ms, <<109, 115>>) THEN SentLater(DocThen25, Variant("Ev_dial_2etimeout", UNIT), Present(<<100, 105, 97, 108>>), DecimalText(DocThen25.dial_ms) \o <<109, 115>>) ELSE Failed(DocThen25, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then(Called(data, Variant("Call_dial__endpoint", UNIT)), DocThen25Step))
      [] block = "onentry Opening" -> (IF CountIsTime(data.open_bound_ms, <<109, 115>>) THEN SentLater(data, Variant("Ev_open_2etimeout", UNIT), Present(<<111, 112, 101, 110, 95, 98, 111, 117, 110, 100>>), DecimalText(data.open_bound_ms) \o <<109, 115>>) ELSE Failed(data, <<Variant("Ev_error_2eexecution", UNIT)>>))
      [] block = "onentry SentInitSyn" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen26Step(DocThen26) == (IF CountIsTime(DocThen26.init_ack_step_ms, <<109, 115>>) THEN SentLater(DocThen26, Variant("Ev_init__ack_2etimeout", UNIT), Present(<<115, 116, 101, 112>>), DecimalText(DocThen26.init_ack_step_ms) \o <<109, 115>>) ELSE Failed(DocThen26, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then(Called(data, Variant("Call_send__init__syn", UNIT)), DocThen26Step))
      [] block = "onentry GotInitAck" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen27Step(DocThen27) == (IF CountIsTime(DocThen27.open_ack_step_ms, <<109, 115>>) THEN SentLater(DocThen27, Variant("Ev_open__ack_2etimeout", UNIT), Present(<<115, 116, 101, 112>>), DecimalText(DocThen27.open_ack_step_ms) \o <<109, 115>>) ELSE Failed(DocThen27, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then(Called(data, Variant("Call_send__open__syn", UNIT)), DocThen27Step))
      [] block = "onentry Accepting" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen28Step(DocThen28) == (IF CountIsTime(DocThen28.accept_bound_ms, <<109, 115>>) THEN SentLater(DocThen28, Variant("Ev_accepting_2einactivity__timeout", UNIT), Present(<<97, 99, 99, 101, 112, 116, 95, 98, 111, 117, 110, 100>>), DecimalText(DocThen28.accept_bound_ms) \o <<109, 115>>) ELSE Failed(DocThen28, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then(Called(data, Variant("Call_take__link", UNIT)), DocThen28Step))
      [] block = "onentry AwaitingInitSyn" -> (IF CountIsTime(data.init_syn_step_ms, <<109, 115>>) THEN SentLater(data, Variant("Ev_accepting_2einactivity__timeout", UNIT), Present(<<115, 116, 101, 112>>), DecimalText(data.init_syn_step_ms) \o <<109, 115>>) ELSE Failed(data, <<Variant("Ev_error_2eexecution", UNIT)>>))
      [] block = "onentry SentInitAck" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen29Step(DocThen29) == (IF CountIsTime(DocThen29.open_syn_step_ms, <<109, 115>>) THEN SentLater(DocThen29, Variant("Ev_accepting_2einactivity__timeout", UNIT), Present(<<115, 116, 101, 112>>), DecimalText(DocThen29.open_syn_step_ms) \o <<109, 115>>) ELSE Failed(DocThen29, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then(Called(data, Variant("Call_send__init__ack__with__cookie", UNIT)), DocThen29Step))
      [] block = "onentry Established" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen36Step(DocThen36) == (IF CountIsTime(DocThen36.keepalive_ms, <<109, 115>>) THEN SentLater(DocThen36, Variant("Ev_keepalive_2etick", UNIT), Present(<<107, 101, 101, 112, 97, 108, 105, 118, 101>>), DecimalText(DocThen36.keepalive_ms) \o <<109, 115>>) ELSE Failed(DocThen36, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then((LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen35Step(DocThen35) == Unchanged([DocThen35 EXCEPT !.armed_sent_ms = DocThen35.sent_ms]) IN Then((LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen33Step(DocThen33) == (LET (* @type: (Int) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocGot34Step(DocGot34) == (IF CountIsTime(DocGot34, <<109, 115>>) THEN SentLater(DocThen33, Variant("Ev_lease_2echeck", UNIT), Present(<<108, 101, 97, 115, 101>>), DecimalText(DocGot34) \o <<109, 115>>) ELSE Failed(DocThen33, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Computed(DocThen33, Add("uint64", DocThen33.lease_ms, 1), DocGot34Step, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then((LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen32Step(DocThen32) == Unchanged([DocThen32 EXCEPT !.armed_heard_ms = DocThen32.heard_ms]) IN Then((LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen31Step(DocThen31) == Called(DocThen31, Variant("Call_bring__up", UNIT)) IN Then((LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen30Step(DocThen30) == Called(DocThen30, Variant("Call_record__established__at", UNIT)) IN Then(Called(data, Variant("Call_enable__rx__tx__regions", UNIT)), DocThen30Step)), DocThen31Step)), DocThen32Step)), DocThen33Step)), DocThen35Step)), DocThen36Step))
      [] block = "onentry Closing" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen37Step(DocThen37) == (IF CountIsTime(DocThen37.closing_ms, <<109, 115>>) THEN SentLater(DocThen37, Variant("Ev_closing_2etimeout", UNIT), Present(<<99, 108, 111, 115, 105, 110, 103>>), DecimalText(DocThen37.closing_ms) \o <<109, 115>>) ELSE Failed(DocThen37, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then(Called(data, Variant("Call_send__close__frame__with__reason", [reason |-> data.close_reason])), DocThen37Step))
      [] block = "onentry Released" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen38Step(DocThen38) == Called(DocThen38, Variant("Call_free__pool__slots", UNIT)) IN Then(Called(data, Variant("Call_release__link", UNIT)), DocThen38Step))
      [] block = "onentry Departing" -> Called(data, Variant("Call_release__link", UNIT))
      [] block = "onentry Backoff" -> (IF CountIsTime(data.backoff_ms, <<109, 115>>) THEN SentLater(data, Variant("Ev_backoff_2eover", UNIT), Present(<<98, 97, 99, 107, 111, 102, 102>>), DecimalText(data.backoff_ms) \o <<109, 115>>) ELSE Failed(data, <<Variant("Ev_error_2eexecution", UNIT)>>))
      [] block = "onentry GroupOpening" -> Called(data, Variant("Call_open__multicast__link", UNIT))
      [] block = "onentry GroupRunning" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen40Step(DocThen40) == (IF CountIsTime(DocThen40.join_interval_ms, <<109, 115>>) THEN SentLater(DocThen40, Variant("Ev_join_2etick", UNIT), Present(<<98, 101, 97, 99, 111, 110>>), DecimalText(DocThen40.join_interval_ms) \o <<109, 115>>) ELSE Failed(DocThen40, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then((LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen39Step(DocThen39) == Called(DocThen39, Variant("Call_send__join", UNIT)) IN Then(Called(data, Variant("Call_enter__running", UNIT)), DocThen39Step)), DocThen40Step))
      [] block = "onentry GroupStopped" -> Called(data, Variant("Call_release__multicast__link", UNIT))
      [] block = "onentry MemberActive" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen42Step(DocThen42) == (LET (* @type: (Int) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocGot43Step(DocGot43) == (IF CountIsTime(DocGot43, <<109, 115>>) THEN SentLater(DocThen42, Variant("Ev_lease_2echeck", UNIT), Present(<<108, 101, 97, 115, 101>>), DecimalText(DocGot43) \o <<109, 115>>) ELSE Failed(DocThen42, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Computed(DocThen42, Add("uint64", DocThen42.lease_ms, 1), DocGot43Step, <<Variant("Ev_error_2eexecution", UNIT)>>)) IN Then((LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen41Step(DocThen41) == Unchanged([DocThen41 EXCEPT !.armed_heard_ms = DocThen41.heard_ms]) IN Then(Called(data, Variant("Call_init__rx__seq", UNIT)), DocThen41Step)), DocThen42Step))
      [] block = "onentry MemberExpired" -> Called(data, Variant("Call_emit__peer__lost", UNIT))
      [] block = "onexit Dialing" -> Cancelled(data, <<100, 105, 97, 108>>)
      [] block = "onexit Opening" -> Cancelled(data, <<111, 112, 101, 110, 95, 98, 111, 117, 110, 100>>)
      [] block = "onexit SentInitSyn" -> Cancelled(data, <<115, 116, 101, 112>>)
      [] block = "onexit GotInitAck" -> Cancelled(data, <<115, 116, 101, 112>>)
      [] block = "onexit Accepting" -> Cancelled(data, <<97, 99, 99, 101, 112, 116, 95, 98, 111, 117, 110, 100>>)
      [] block = "onexit AwaitingInitSyn" -> Cancelled(data, <<115, 116, 101, 112>>)
      [] block = "onexit SentInitAck" -> Cancelled(data, <<115, 116, 101, 112>>)
      [] block = "onexit Established" -> (LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen45Step(DocThen45) == Cancelled(DocThen45, <<107, 101, 101, 112, 97, 108, 105, 118, 101>>) IN Then((LET (* @type: ($data) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool}; *) DocThen44Step(DocThen44) == Cancelled(DocThen44, <<108, 101, 97, 115, 101>>) IN Then(Called(data, Variant("Call_leave__established", UNIT)), DocThen44Step)), DocThen45Step))
      [] block = "onexit Closing" -> Cancelled(data, <<99, 108, 111, 115, 105, 110, 103>>)
      [] block = "onexit Backoff" -> Cancelled(data, <<98, 97, 99, 107, 111, 102, 102>>)
      [] block = "onexit GroupRunning" -> Cancelled(data, <<98, 101, 97, 99, 111, 110>>)
      [] block = "onexit MemberActive" -> Cancelled(data, <<108, 101, 97, 115, 101>>)
      [] OTHER -> Unchanged(data)

\* The document calls no seam.
\* @type: Set(Str);
DocInvokers == {}

\* @type: Set($services);
DocServicesStart == {[v \in {} |-> 0]}

\* @type: Set($services);
DocServices == {[v \in {} |-> 0]}

\* @type: (Str, $data, $event, $fconf, $services) => Set($fanswer);
DocInvoke(state, data, event, conf, sv) == {}

\* The queue of no event.
\* @type: $fqueue;
QueueEmpty ==
    [len |-> 0,
     over |-> FALSE,
     s1 |-> DocNoEvent]

\* The events of q, then those of s (AppendixD.tla's \o), with over where
\* they are more than the capacity.
\* @type: ($fqueue, Seq($event)) => $fqueue;
QueueCat(q, s) ==
    [len |-> q.len + Len(s),
     over |-> q.over \/ q.len + Len(s) > QueueCapacity,
     s1 |-> IF 1 <= q.len THEN q.s1 ELSE IF 1 - q.len <= Len(s) THEN s[1 - q.len] ELSE DocNoEvent]

\* The events of q but its first (AppendixD.tla's Tail).
\* @type: $fqueue => $fqueue;
QueueTail(q) ==
    [len |-> q.len - 1,
     over |-> q.over,
     s1 |-> DocNoEvent]

\* The events q holds, as the sequence AppendixD.tla holds.
\* @type: $fqueue => Seq($event);
QueueSeq(q) == SubSeq(<<q.s1>>, 1, IF q.len > QueueCapacity THEN QueueCapacity ELSE q.len)

\* The queue of no event.
\* @type: $fdelayed;
DelayedEmpty ==
    [len |-> 0,
     over |-> FALSE,
     s1 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s2 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>]]

\* The sends s in the slots of q, with over where q was or where the most
\* held at once while they were made, peak, are more than the capacity
\* (Effects.tla's Timed and TimedPeak).
\* @type: ($fdelayed, Seq($pending), Int) => $fdelayed;
DelayedOf(q, s, peak) ==
    [len |-> Len(s),
     over |-> q.over \/ peak > DelayedCapacity,
     s1 |-> IF 1 <= Len(s) THEN s[1] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s2 |-> IF 2 <= Len(s) THEN s[2] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>]]

\* The event at the place i of q.
\* @type: ($fdelayed, Int) => $pending;
DelayedAt(q, i) ==
    CASE i = 1 -> q.s1
      [] i = 2 -> q.s2
      [] OTHER -> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>]

\* The events of q but the one at the place i.
\* @type: ($fdelayed, Int) => $fdelayed;
DelayedRemove(q, i) ==
    [len |-> q.len - 1,
     over |-> q.over,
     s1 |-> IF 1 < i THEN q.s1 ELSE q.s2,
     s2 |-> IF 2 < i THEN q.s2 ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>]]

\* The events q holds, as the sequence AppendixD.tla holds.
\* @type: $fdelayed => Seq($pending);
DelayedSeq(q) == SubSeq(<<q.s1,
                          q.s2>>, 1, IF q.len > DelayedCapacity THEN DelayedCapacity ELSE q.len)

\* No queue was ever given more events than its capacity: past it a queue
\* is no longer AppendixD.tla's, so a run that reaches it is a violation,
\* never an event dropped.
\* @type: Bool;
NoOverflow == ~internalQueue.over /\ ~externalQueue.over /\ ~delayed.over

\* The rows written in each state, in document order (AppendixD.tla's
\* TransitionsOf), which a trace names a row by.
\* @type: Str => Seq(Int);
TransitionsOf(s) ==
    CASE s = "Idle" -> <<1, 2, 3, 4, 5, 6>>
      [] s = "Dialing" -> <<7, 8, 9, 10, 11, 12, 13>>
      [] s = "Opening" -> <<14, 15, 16, 17, 18, 19, 20>>
      [] s = "SentInitSyn" -> <<21, 22>>
      [] s = "GotInitAck" -> <<23, 24>>
      [] s = "Accepting" -> <<25, 26, 27, 28, 29, 30>>
      [] s = "AwaitingInitSyn" -> <<31>>
      [] s = "SentInitAck" -> <<32, 33, 34, 35, 36>>
      [] s = "Established" -> <<37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52>>
      [] s = "Closing" -> <<53, 54>>
      [] s = "Released" -> <<55, 56, 57, 58, 59>>
      [] s = "Departing" -> <<60, 61>>
      [] s = "Backoff" -> <<62, 63>>
      [] s = "Held" -> <<64, 65>>
      [] s = "GroupOpening" -> <<66, 67>>
      [] s = "GroupRunning" -> <<68, 69, 70>>
      [] s = "GroupStopped" -> <<71>>
      [] s = "MemberActive" -> <<72, 73, 74, 75>>
      [] s = "MemberExpired" -> <<76>>
      [] OTHER -> <<>>

\* Each state and a proper ancestor of it (AppendixD.tla's IsDescendant).
\* @type: Set(<<Str, Str>>);
DescendantPairs == {<<"SentInitSyn", "Opening">>,
                    <<"GotInitAck", "Opening">>,
                    <<"AwaitingInitSyn", "Accepting">>,
                    <<"SentInitAck", "Accepting">>}

\* AppendixD.tla's Machine.
\* @type: $fmachine;
Machine == [conf |-> active, hist |-> recorded, data |-> datamodel,
            intq |-> internalQueue, extq |-> externalQueue, delayed |-> delayed,
            armed |-> delayed, event |-> currentEvent, phase |-> phase, calls |-> <<>>,
            cut |-> FALSE, made |-> <<>>, inv |-> invoking]

\* @type: $ftold;
NoTold == [exited |-> <<>>, fired |-> <<>>, entered |-> <<>>, called |-> <<>>]

\* AppendixD.tla's Unstarted.
\* @type: $fmachine;
Unstarted == [conf |-> Inactive, hist |-> UnrecordedHistories,
              data |-> DocData0, intq |-> QueueEmpty, extq |-> QueueEmpty,
              delayed |-> DelayedEmpty, armed |-> DelayedEmpty,
              event |-> DocNoEvent, phase |-> "start", calls |-> <<>>, cut |-> FALSE,
              made |-> <<>>, inv |-> {}]

\* @type: $fmachine => $fmachine;
Kept(m) == [m EXCEPT !.calls = <<>>, !.cut = FALSE, !.made = <<>>]

\* AppendixD.tla's RunBlock, of a block the document writes: the block's
\* timers run on the sends pending as it begins (Effects.tla's Timed), the
\* most held at once while they ran is held to the capacity, and the sends
\* they made are told by mark and delay (Effects.tla's TimedMade).
\* @type: (Str, $fmachine) => $fmachine;
RunBlock(b, m) ==
    LET blockPending == DelayedSeq(m.delayed)
        blockArmed == DelayedSeq(m.armed)
        blockEffect == DocExecute(b, m.data, m.event, m.conf, blockPending)
    IN  [m EXCEPT !.data = blockEffect.data, !.intq = QueueCat(@, blockEffect.raise),
                  !.extq = QueueCat(@, blockEffect.send),
                  !.delayed = DelayedOf(@, Timed(blockPending, blockEffect.timers, blockArmed),
                                        TimedPeak(blockPending, blockEffect.timers, blockArmed)),
                  !.calls = @ \o blockEffect.call, !.cut = @ \/ blockEffect.cut,
                  !.made = @ \o TimedMade(blockPending, blockEffect.timers, blockArmed)]

\* AppendixD.tla's SelectEventlessTransitions.
\* @type: $fmachine => $fselection;
SelectEventlessTransitions(m) ==
    [pick |-> <<0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0>>, raise |-> <<>>, cut |-> FALSE]

\* AppendixD.tla's SelectTransitions.
\* @type: ($event, $fmachine) => $fselection;
SelectTransitions(e, m) ==
    LET ev_c37 == DocGuard("heard_ms !== armed_heard_ms", m.data, m.event, m.conf)
        ev_c41 == DocGuard("sent_ms !== armed_sent_ms", m.data, m.event, m.conf)
        ev_c72 == DocGuard("heard_ms !== armed_heard_ms", m.data, m.event, m.conf)
        ev_f1 == IF m.conf.s_Idle THEN (IF (VariantTag(e) \in {"Ev_link_2eopen"}) THEN 1 ELSE (IF (VariantTag(e) \in {"Ev_link_2etaken"}) THEN 2 ELSE (IF (VariantTag(e) \in {"Ev_group_2ecreate"}) THEN 3 ELSE (IF (VariantTag(e) \in {"Ev_member_2ediscovered"}) THEN 4 ELSE (IF (VariantTag(e) \in {"Ev_dial_2eended"}) THEN 5 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 6 ELSE 0)))))) ELSE 0
        ev_f2 == IF m.conf.s_Dialing THEN (IF (VariantTag(e) \in {"Ev_dial_2emade"}) THEN 7 ELSE (IF (VariantTag(e) \in {"Ev_dial_2etimeout"}) THEN 8 ELSE (IF (VariantTag(e) \in {"Ev_dial_2enext"}) THEN 9 ELSE (IF (VariantTag(e) \in {"Ev_dial_2eexhausted"}) THEN 10 ELSE (IF (VariantTag(e) \in {"Ev_dial_2eended"}) THEN 11 ELSE (IF (VariantTag(e) \in {"Ev_dial_2egone"}) THEN 12 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 13 ELSE 0))))))) ELSE 0
        ev_f3 == IF m.conf.s_SentInitSyn THEN (IF (VariantTag(e) \in {"Ev_init__ack_2ereceived"}) THEN 21 ELSE (IF (VariantTag(e) \in {"Ev_init__ack_2etimeout"}) THEN 22 ELSE (IF (VariantTag(e) \in {"Ev_open_2etimeout"}) THEN 14 ELSE (IF (VariantTag(e) \in {"Ev_framing_2eerror"}) THEN 15 ELSE (IF (VariantTag(e) \in {"Ev_establishment_2eext__rejected"}) THEN 16 ELSE (IF (VariantTag(e) \in {"Ev_handshake_2eheld"}) THEN 17 ELSE (IF (VariantTag(e) \in {"Ev_peer_2eclose"}) THEN 18 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 19 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 20 ELSE 0))))))))) ELSE 0
        ev_f4 == IF m.conf.s_GotInitAck THEN (IF (VariantTag(e) \in {"Ev_open__ack_2ereceived"}) THEN 23 ELSE (IF (VariantTag(e) \in {"Ev_open__ack_2etimeout"}) THEN 24 ELSE (IF (VariantTag(e) \in {"Ev_open_2etimeout"}) THEN 14 ELSE (IF (VariantTag(e) \in {"Ev_framing_2eerror"}) THEN 15 ELSE (IF (VariantTag(e) \in {"Ev_establishment_2eext__rejected"}) THEN 16 ELSE (IF (VariantTag(e) \in {"Ev_handshake_2eheld"}) THEN 17 ELSE (IF (VariantTag(e) \in {"Ev_peer_2eclose"}) THEN 18 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 19 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 20 ELSE 0))))))))) ELSE 0
        ev_f5 == IF m.conf.s_AwaitingInitSyn THEN (IF (VariantTag(e) \in {"Ev_init__syn_2ereceived"}) THEN 31 ELSE (IF (VariantTag(e) \in {"Ev_accepting_2einactivity__timeout"}) THEN 25 ELSE (IF (VariantTag(e) \in {"Ev_framing_2eerror"}) THEN 26 ELSE (IF (VariantTag(e) \in {"Ev_establishment_2eext__rejected"}) THEN 27 ELSE (IF (VariantTag(e) \in {"Ev_peer_2eclose"}) THEN 28 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 29 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 30 ELSE 0))))))) ELSE 0
        ev_f6 == IF m.conf.s_SentInitAck THEN (IF (VariantTag(e) \in {"Ev_open__syn_2ereceived"}) THEN 32 ELSE (IF (VariantTag(e) \in {"Ev_admission_2eto__self"}) THEN 33 ELSE (IF (VariantTag(e) \in {"Ev_admission_2esession__cap"}) THEN 34 ELSE (IF (VariantTag(e) \in {"Ev_admission_2elink__cap"}) THEN 35 ELSE (IF (VariantTag(e) \in {"Ev_admission_2eauth__refused"}) THEN 36 ELSE (IF (VariantTag(e) \in {"Ev_accepting_2einactivity__timeout"}) THEN 25 ELSE (IF (VariantTag(e) \in {"Ev_framing_2eerror"}) THEN 26 ELSE (IF (VariantTag(e) \in {"Ev_establishment_2eext__rejected"}) THEN 27 ELSE (IF (VariantTag(e) \in {"Ev_peer_2eclose"}) THEN 28 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 29 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 30 ELSE 0))))))))))) ELSE 0
        ev_f7 == IF m.conf.s_Established THEN (IF ((VariantTag(e) \in {"Ev_lease_2echeck"}) /\ ev_c37.holds) THEN 37 ELSE (IF (VariantTag(e) \in {"Ev_lease_2echeck"}) THEN 38 ELSE (IF (VariantTag(e) \in {"Ev_lease_2echeck"}) THEN 39 ELSE (IF (VariantTag(e) \in {"Ev_lease_2echeck"}) THEN 40 ELSE (IF ((VariantTag(e) \in {"Ev_keepalive_2etick"}) /\ ev_c41.holds) THEN 41 ELSE (IF (VariantTag(e) \in {"Ev_keepalive_2etick"}) THEN 42 ELSE (IF (VariantTag(e) \in {"Ev_session_2eclose"}) THEN 43 ELSE (IF (VariantTag(e) \in {"Ev_framing_2eerror"}) THEN 44 ELSE (IF (VariantTag(e) \in {"Ev_tx_2econgestion_2eexhaust"}) THEN 45 ELSE (IF (VariantTag(e) \in {"Ev_peer_2eclose"}) THEN 46 ELSE (IF (VariantTag(e) \in {"Ev_link_2efailing"}) THEN 47 ELSE (IF (VariantTag(e) \in {"Ev_link_2efailing"}) THEN 48 ELSE (IF (VariantTag(e) \in {"Ev_link_2efailing"}) THEN 49 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 50 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 51 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 52 ELSE 0)))))))))))))))) ELSE 0
        ev_f8 == IF m.conf.s_Closing THEN (IF (VariantTag(e) \in {"Ev_closing_2etimeout"}) THEN 53 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 54 ELSE 0)) ELSE 0
        ev_f9 == IF m.conf.s_Released THEN (IF (VariantTag(e) \in {"Ev_dial_2enext"}) THEN 55 ELSE (IF (VariantTag(e) \in {"Ev_dial_2eexhausted"}) THEN 56 ELSE (IF (VariantTag(e) \in {"Ev_dial_2eended"}) THEN 57 ELSE (IF (VariantTag(e) \in {"Ev_link_2egone"}) THEN 58 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 59 ELSE 0))))) ELSE 0
        ev_f10 == IF m.conf.s_Departing THEN (IF (VariantTag(e) \in {"Ev_departure_2etold"}) THEN 60 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 61 ELSE 0)) ELSE 0
        ev_f11 == IF m.conf.s_Backoff THEN (IF (VariantTag(e) \in {"Ev_backoff_2eover"}) THEN 62 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 63 ELSE 0)) ELSE 0
        ev_f12 == IF m.conf.s_Held THEN (IF (VariantTag(e) \in {"Ev_held_2eover"}) THEN 64 ELSE (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 65 ELSE 0)) ELSE 0
        ev_f13 == IF m.conf.s_GroupOpening THEN (IF (VariantTag(e) \in {"Ev_link_2eready"}) THEN 66 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 67 ELSE 0)) ELSE 0
        ev_f14 == IF m.conf.s_GroupRunning THEN (IF (VariantTag(e) \in {"Ev_join_2etick"}) THEN 68 ELSE (IF (VariantTag(e) \in {"Ev_multicast_2estop"}) THEN 69 ELSE (IF (VariantTag(e) \in {"Ev_link_2elost"}) THEN 70 ELSE 0))) ELSE 0
        ev_f15 == IF m.conf.s_GroupStopped THEN (IF (VariantTag(e) \in {"Ev_link_2eclose"}) THEN 71 ELSE 0) ELSE 0
        ev_f16 == IF m.conf.s_MemberActive THEN (IF ((VariantTag(e) \in {"Ev_lease_2echeck"}) /\ ev_c72.holds) THEN 72 ELSE (IF (VariantTag(e) \in {"Ev_lease_2echeck"}) THEN 73 ELSE (IF (VariantTag(e) \in {"Ev_member_2erejoined"}) THEN 74 ELSE (IF (VariantTag(e) \in {"Ev_member_2elost"}) THEN 75 ELSE 0)))) ELSE 0
        ev_f17 == IF m.conf.s_MemberExpired THEN (IF (VariantTag(e) \in {"Ev_member_2erecycle"}) THEN 76 ELSE 0) ELSE 0
        ev_d1_r == ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))
        ev_d2_r == ((ev_f2 = 7) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))
        ev_d3_r == ((ev_f3 = 22) \/ (ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))
        ev_d4_r == ((ev_f4 = 23) \/ (ev_f4 = 24) \/ (ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))
        ev_d5_r == ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))
        ev_d6_r == ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36) \/ (ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))
        ev_d7_r == ((ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))
        ev_d8_r == ((ev_f8 = 53) \/ (ev_f8 = 54))
        ev_d9_r == ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))
        ev_d10_r == ((ev_f10 = 60) \/ (ev_f10 = 61))
        ev_d11_r == ((ev_f11 = 62) \/ (ev_f11 = 63))
        ev_d12_r == ((ev_f12 = 64) \/ (ev_f12 = 65))
        ev_d13_r == ((ev_f13 = 66) \/ (ev_f13 = 67))
        ev_d14_r == ((ev_f14 = 69) \/ (ev_f14 = 70))
        ev_d16_r == ((ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75))
        ev_k1_1 == ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))
        ev_br == (m.conf.s_Idle \/ m.conf.s_Dialing \/ m.conf.s_Opening \/ m.conf.s_SentInitSyn \/ m.conf.s_GotInitAck \/ m.conf.s_Accepting \/ m.conf.s_AwaitingInitSyn \/ m.conf.s_SentInitAck \/ m.conf.s_Established \/ m.conf.s_Closing \/ m.conf.s_Released \/ m.conf.s_Departing \/ m.conf.s_Backoff \/ m.conf.s_Held \/ m.conf.s_GroupOpening \/ m.conf.s_GroupRunning \/ m.conf.s_GroupStopped \/ m.conf.s_MemberActive \/ m.conf.s_MemberExpired \/ m.conf.s_Closed)
        ev_x2_1 == (ev_d2_r /\ ev_d1_r /\ ev_br)
        ev_k2_2 == (((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13)) /\ ~(RemoveConflicts /\ ev_k1_1 /\ ev_x2_1 /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))))
        ev_k2_1 == (ev_k1_1 /\ ~(RemoveConflicts /\ ev_k2_2 /\ ev_x2_1))
        ev_b2 == (m.conf.s_SentInitSyn \/ m.conf.s_GotInitAck)
        ev_x3_1 == (((ev_f3 = 21) /\ ev_d1_r /\ ev_b2) \/ (ev_d3_r /\ ev_d1_r /\ ev_br))
        ev_x3_2 == (((ev_f3 = 21) /\ ev_d2_r /\ ev_b2) \/ (ev_d3_r /\ ev_d2_r /\ ev_br))
        ev_k3_3 == (((ev_f3 = 21) \/ (ev_f3 = 22) \/ (ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20)) /\ ~(RemoveConflicts /\ ((ev_k2_1 /\ ev_x3_1 /\ ((((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (((ev_f3 = 21) \/ (ev_f3 = 22)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))))) \/ (ev_k2_2 /\ ev_x3_2 /\ ((((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (((ev_f3 = 21) \/ (ev_f3 = 22)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))))))))
        ev_k3_1 == (ev_k2_1 /\ ~(RemoveConflicts /\ ev_k3_3 /\ ev_x3_1))
        ev_k3_2 == (ev_k2_2 /\ ~(RemoveConflicts /\ ev_k3_3 /\ ev_x3_2))
        ev_x4_1 == (ev_d4_r /\ ev_d1_r /\ ev_br)
        ev_x4_2 == (ev_d4_r /\ ev_d2_r /\ ev_br)
        ev_x4_3 == ((ev_d4_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d4_r /\ ev_d3_r /\ ev_br))
        ev_k4_4 == (((ev_f4 = 23) \/ (ev_f4 = 24) \/ (ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20)) /\ ~(((ev_f3 = 14) /\ (ev_f4 = 14)) \/ ((ev_f3 = 15) /\ (ev_f4 = 15)) \/ ((ev_f3 = 16) /\ (ev_f4 = 16)) \/ ((ev_f3 = 17) /\ (ev_f4 = 17)) \/ ((ev_f3 = 18) /\ (ev_f4 = 18)) \/ ((ev_f3 = 19) /\ (ev_f4 = 19)) \/ ((ev_f3 = 20) /\ (ev_f4 = 20))) /\ ~(RemoveConflicts /\ ((ev_k3_1 /\ ev_x4_1 /\ ((((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (((ev_f4 = 23) \/ (ev_f4 = 24)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))))) \/ (ev_k3_2 /\ ev_x4_2 /\ ((((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (((ev_f4 = 23) \/ (ev_f4 = 24)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))))) \/ (ev_k3_3 /\ ev_x4_3 /\ ((((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))) \/ (((ev_f4 = 23) \/ (ev_f4 = 24)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))))))
        ev_k4_1 == (ev_k3_1 /\ ~(RemoveConflicts /\ ev_k4_4 /\ ev_x4_1))
        ev_k4_2 == (ev_k3_2 /\ ~(RemoveConflicts /\ ev_k4_4 /\ ev_x4_2))
        ev_k4_3 == (ev_k3_3 /\ ~(RemoveConflicts /\ ev_k4_4 /\ ev_x4_3))
        ev_b5 == (m.conf.s_AwaitingInitSyn \/ m.conf.s_SentInitAck)
        ev_x5_1 == (((ev_f5 = 31) /\ ev_d1_r /\ ev_b5) \/ (ev_d5_r /\ ev_d1_r /\ ev_br))
        ev_x5_2 == (((ev_f5 = 31) /\ ev_d2_r /\ ev_b5) \/ (ev_d5_r /\ ev_d2_r /\ ev_br))
        ev_x5_3 == (((ev_f5 = 31) /\ ev_d3_r /\ ev_b5) \/ (ev_d5_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d5_r /\ ev_d3_r /\ ev_br))
        ev_x5_4 == (((ev_f5 = 31) /\ ev_d4_r /\ ev_b5) \/ (ev_d5_r /\ ev_d4_r /\ ev_br))
        ev_k5_5 == (((ev_f5 = 31) \/ (ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30)) /\ ~(RemoveConflicts /\ ((ev_k4_1 /\ ev_x5_1 /\ ((((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ ((ev_f5 = 31) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))))) \/ (ev_k4_2 /\ ev_x5_2 /\ ((((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ ((ev_f5 = 31) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))))) \/ (ev_k4_3 /\ ev_x5_3 /\ ((((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))) \/ ((ev_f5 = 31) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ ((ev_f5 = 31) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k4_4 /\ ev_x5_4 /\ ((((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))) \/ ((ev_f5 = 31) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ ((ev_f5 = 31) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))))))
        ev_k5_1 == (ev_k4_1 /\ ~(RemoveConflicts /\ ev_k5_5 /\ ev_x5_1))
        ev_k5_2 == (ev_k4_2 /\ ~(RemoveConflicts /\ ev_k5_5 /\ ev_x5_2))
        ev_k5_3 == (ev_k4_3 /\ ~(RemoveConflicts /\ ev_k5_5 /\ ev_x5_3))
        ev_k5_4 == (ev_k4_4 /\ ~(RemoveConflicts /\ ev_k5_5 /\ ev_x5_4))
        ev_x6_1 == (ev_d6_r /\ ev_d1_r /\ ev_br)
        ev_x6_2 == (ev_d6_r /\ ev_d2_r /\ ev_br)
        ev_x6_3 == ((ev_d6_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d6_r /\ ev_d3_r /\ ev_br))
        ev_x6_4 == (ev_d6_r /\ ev_d4_r /\ ev_br)
        ev_x6_5 == ((ev_d6_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d6_r /\ ev_d5_r /\ ev_br))
        ev_k6_6 == (((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36) \/ (ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ ~(((ev_f5 = 25) /\ (ev_f6 = 25)) \/ ((ev_f5 = 26) /\ (ev_f6 = 26)) \/ ((ev_f5 = 27) /\ (ev_f6 = 27)) \/ ((ev_f5 = 28) /\ (ev_f6 = 28)) \/ ((ev_f5 = 29) /\ (ev_f6 = 29)) \/ ((ev_f5 = 30) /\ (ev_f6 = 30))) /\ ~(RemoveConflicts /\ ((ev_k5_1 /\ ev_x6_1 /\ ((((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))))) \/ (ev_k5_2 /\ ev_x6_2 /\ ((((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))))) \/ (ev_k5_3 /\ ev_x6_3 /\ ((((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))) \/ (((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k5_4 /\ ev_x6_4 /\ ((((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))) \/ (((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k5_5 /\ ev_x6_5 /\ ((((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30)) /\ (ev_f5 = 31)) \/ (((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36)) /\ (ev_f5 = 31)))))))
        ev_k6_1 == (ev_k5_1 /\ ~(RemoveConflicts /\ ev_k6_6 /\ ev_x6_1))
        ev_k6_2 == (ev_k5_2 /\ ~(RemoveConflicts /\ ev_k6_6 /\ ev_x6_2))
        ev_k6_3 == (ev_k5_3 /\ ~(RemoveConflicts /\ ev_k6_6 /\ ev_x6_3))
        ev_k6_4 == (ev_k5_4 /\ ~(RemoveConflicts /\ ev_k6_6 /\ ev_x6_4))
        ev_k6_5 == (ev_k5_5 /\ ~(RemoveConflicts /\ ev_k6_6 /\ ev_x6_5))
        ev_x7_1 == (ev_d7_r /\ ev_d1_r /\ ev_br)
        ev_x7_2 == (ev_d7_r /\ ev_d2_r /\ ev_br)
        ev_x7_3 == ((ev_d7_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d7_r /\ ev_d3_r /\ ev_br))
        ev_x7_4 == (ev_d7_r /\ ev_d4_r /\ ev_br)
        ev_x7_5 == ((ev_d7_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d7_r /\ ev_d5_r /\ ev_br))
        ev_x7_6 == (ev_d7_r /\ ev_d6_r /\ ev_br)
        ev_k7_7 == (((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ~(RemoveConflicts /\ ((ev_k6_1 /\ ev_x7_1 /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k6_2 /\ ev_x7_2 /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k6_3 /\ ev_x7_3 /\ ((((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k6_4 /\ ev_x7_4 /\ ((((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k6_5 /\ ev_x7_5 /\ ((((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ (ev_f5 = 31)))) \/ (ev_k6_6 /\ ev_x7_6 /\ ((((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))))))
        ev_k7_1 == (ev_k6_1 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_1))
        ev_k7_2 == (ev_k6_2 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_2))
        ev_k7_3 == (ev_k6_3 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_3))
        ev_k7_4 == (ev_k6_4 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_4))
        ev_k7_5 == (ev_k6_5 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_5))
        ev_k7_6 == (ev_k6_6 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_6))
        ev_x8_1 == (ev_d8_r /\ ev_d1_r /\ ev_br)
        ev_x8_2 == (ev_d8_r /\ ev_d2_r /\ ev_br)
        ev_x8_3 == ((ev_d8_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d8_r /\ ev_d3_r /\ ev_br))
        ev_x8_4 == (ev_d8_r /\ ev_d4_r /\ ev_br)
        ev_x8_5 == ((ev_d8_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d8_r /\ ev_d5_r /\ ev_br))
        ev_x8_6 == (ev_d8_r /\ ev_d6_r /\ ev_br)
        ev_x8_7 == (ev_d8_r /\ ev_d7_r /\ ev_br)
        ev_k8_8 == (((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ~(RemoveConflicts /\ ((ev_k7_1 /\ ev_x8_1 /\ ((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k7_2 /\ ev_x8_2 /\ ((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k7_3 /\ ev_x8_3 /\ ((((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k7_4 /\ ev_x8_4 /\ ((((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k7_5 /\ ev_x8_5 /\ ((((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f8 = 53) \/ (ev_f8 = 54)) /\ (ev_f5 = 31)))) \/ (ev_k7_6 /\ ev_x8_6 /\ ((((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k7_7 /\ ev_x8_7 /\ ((ev_f8 = 53) \/ (ev_f8 = 54)) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))))))
        ev_k8_1 == (ev_k7_1 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_1))
        ev_k8_2 == (ev_k7_2 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_2))
        ev_k8_3 == (ev_k7_3 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_3))
        ev_k8_4 == (ev_k7_4 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_4))
        ev_k8_5 == (ev_k7_5 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_5))
        ev_k8_6 == (ev_k7_6 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_6))
        ev_k8_7 == (ev_k7_7 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_7))
        ev_x9_1 == (ev_d9_r /\ ev_d1_r /\ ev_br)
        ev_x9_2 == (ev_d9_r /\ ev_d2_r /\ ev_br)
        ev_x9_3 == ((ev_d9_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d9_r /\ ev_d3_r /\ ev_br))
        ev_x9_4 == (ev_d9_r /\ ev_d4_r /\ ev_br)
        ev_x9_5 == ((ev_d9_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d9_r /\ ev_d5_r /\ ev_br))
        ev_x9_6 == (ev_d9_r /\ ev_d6_r /\ ev_br)
        ev_x9_7 == (ev_d9_r /\ ev_d7_r /\ ev_br)
        ev_x9_8 == (ev_d9_r /\ ev_d8_r /\ ev_br)
        ev_k9_9 == (((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ~(RemoveConflicts /\ ((ev_k8_1 /\ ev_x9_1 /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k8_2 /\ ev_x9_2 /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k8_3 /\ ev_x9_3 /\ ((((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k8_4 /\ ev_x9_4 /\ ((((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k8_5 /\ ev_x9_5 /\ ((((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ (ev_f5 = 31)))) \/ (ev_k8_6 /\ ev_x9_6 /\ ((((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k8_7 /\ ev_x9_7 /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k8_8 /\ ev_x9_8 /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59)) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))))))
        ev_k9_1 == (ev_k8_1 /\ ~(RemoveConflicts /\ ev_k9_9 /\ ev_x9_1))
        ev_k9_2 == (ev_k8_2 /\ ~(RemoveConflicts /\ ev_k9_9 /\ ev_x9_2))
        ev_k9_3 == (ev_k8_3 /\ ~(RemoveConflicts /\ ev_k9_9 /\ ev_x9_3))
        ev_k9_4 == (ev_k8_4 /\ ~(RemoveConflicts /\ ev_k9_9 /\ ev_x9_4))
        ev_k9_5 == (ev_k8_5 /\ ~(RemoveConflicts /\ ev_k9_9 /\ ev_x9_5))
        ev_k9_6 == (ev_k8_6 /\ ~(RemoveConflicts /\ ev_k9_9 /\ ev_x9_6))
        ev_k9_7 == (ev_k8_7 /\ ~(RemoveConflicts /\ ev_k9_9 /\ ev_x9_7))
        ev_k9_8 == (ev_k8_8 /\ ~(RemoveConflicts /\ ev_k9_9 /\ ev_x9_8))
        ev_x10_1 == (ev_d10_r /\ ev_d1_r /\ ev_br)
        ev_x10_2 == (ev_d10_r /\ ev_d2_r /\ ev_br)
        ev_x10_3 == ((ev_d10_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d10_r /\ ev_d3_r /\ ev_br))
        ev_x10_4 == (ev_d10_r /\ ev_d4_r /\ ev_br)
        ev_x10_5 == ((ev_d10_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d10_r /\ ev_d5_r /\ ev_br))
        ev_x10_6 == (ev_d10_r /\ ev_d6_r /\ ev_br)
        ev_x10_7 == (ev_d10_r /\ ev_d7_r /\ ev_br)
        ev_x10_8 == (ev_d10_r /\ ev_d8_r /\ ev_br)
        ev_x10_9 == (ev_d10_r /\ ev_d9_r /\ ev_br)
        ev_k10_10 == (((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ~(RemoveConflicts /\ ((ev_k9_1 /\ ev_x10_1 /\ ((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k9_2 /\ ev_x10_2 /\ ((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k9_3 /\ ev_x10_3 /\ ((((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k9_4 /\ ev_x10_4 /\ ((((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k9_5 /\ ev_x10_5 /\ ((((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f10 = 60) \/ (ev_f10 = 61)) /\ (ev_f5 = 31)))) \/ (ev_k9_6 /\ ev_x10_6 /\ ((((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k9_7 /\ ev_x10_7 /\ ((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k9_8 /\ ev_x10_8 /\ ((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))) \/ (ev_k9_9 /\ ev_x10_9 /\ ((ev_f10 = 60) \/ (ev_f10 = 61)) /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))))))
        ev_k10_1 == (ev_k9_1 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_1))
        ev_k10_2 == (ev_k9_2 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_2))
        ev_k10_3 == (ev_k9_3 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_3))
        ev_k10_4 == (ev_k9_4 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_4))
        ev_k10_5 == (ev_k9_5 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_5))
        ev_k10_6 == (ev_k9_6 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_6))
        ev_k10_7 == (ev_k9_7 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_7))
        ev_k10_8 == (ev_k9_8 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_8))
        ev_k10_9 == (ev_k9_9 /\ ~(RemoveConflicts /\ ev_k10_10 /\ ev_x10_9))
        ev_x11_1 == (ev_d11_r /\ ev_d1_r /\ ev_br)
        ev_x11_2 == (ev_d11_r /\ ev_d2_r /\ ev_br)
        ev_x11_3 == ((ev_d11_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d11_r /\ ev_d3_r /\ ev_br))
        ev_x11_4 == (ev_d11_r /\ ev_d4_r /\ ev_br)
        ev_x11_5 == ((ev_d11_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d11_r /\ ev_d5_r /\ ev_br))
        ev_x11_6 == (ev_d11_r /\ ev_d6_r /\ ev_br)
        ev_x11_7 == (ev_d11_r /\ ev_d7_r /\ ev_br)
        ev_x11_8 == (ev_d11_r /\ ev_d8_r /\ ev_br)
        ev_x11_9 == (ev_d11_r /\ ev_d9_r /\ ev_br)
        ev_x11_10 == (ev_d11_r /\ ev_d10_r /\ ev_br)
        ev_k11_11 == (((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ~(RemoveConflicts /\ ((ev_k10_1 /\ ev_x11_1 /\ ((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k10_2 /\ ev_x11_2 /\ ((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k10_3 /\ ev_x11_3 /\ ((((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k10_4 /\ ev_x11_4 /\ ((((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k10_5 /\ ev_x11_5 /\ ((((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f11 = 62) \/ (ev_f11 = 63)) /\ (ev_f5 = 31)))) \/ (ev_k10_6 /\ ev_x11_6 /\ ((((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k10_7 /\ ev_x11_7 /\ ((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k10_8 /\ ev_x11_8 /\ ((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))) \/ (ev_k10_9 /\ ev_x11_9 /\ ((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))) \/ (ev_k10_10 /\ ev_x11_10 /\ ((ev_f11 = 62) \/ (ev_f11 = 63)) /\ ((ev_f10 = 60) \/ (ev_f10 = 61))))))
        ev_k11_1 == (ev_k10_1 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_1))
        ev_k11_2 == (ev_k10_2 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_2))
        ev_k11_3 == (ev_k10_3 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_3))
        ev_k11_4 == (ev_k10_4 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_4))
        ev_k11_5 == (ev_k10_5 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_5))
        ev_k11_6 == (ev_k10_6 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_6))
        ev_k11_7 == (ev_k10_7 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_7))
        ev_k11_8 == (ev_k10_8 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_8))
        ev_k11_9 == (ev_k10_9 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_9))
        ev_k11_10 == (ev_k10_10 /\ ~(RemoveConflicts /\ ev_k11_11 /\ ev_x11_10))
        ev_x12_1 == (ev_d12_r /\ ev_d1_r /\ ev_br)
        ev_x12_2 == (ev_d12_r /\ ev_d2_r /\ ev_br)
        ev_x12_3 == ((ev_d12_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d12_r /\ ev_d3_r /\ ev_br))
        ev_x12_4 == (ev_d12_r /\ ev_d4_r /\ ev_br)
        ev_x12_5 == ((ev_d12_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d12_r /\ ev_d5_r /\ ev_br))
        ev_x12_6 == (ev_d12_r /\ ev_d6_r /\ ev_br)
        ev_x12_7 == (ev_d12_r /\ ev_d7_r /\ ev_br)
        ev_x12_8 == (ev_d12_r /\ ev_d8_r /\ ev_br)
        ev_x12_9 == (ev_d12_r /\ ev_d9_r /\ ev_br)
        ev_x12_10 == (ev_d12_r /\ ev_d10_r /\ ev_br)
        ev_x12_11 == (ev_d12_r /\ ev_d11_r /\ ev_br)
        ev_k12_12 == (((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ~(RemoveConflicts /\ ((ev_k11_1 /\ ev_x12_1 /\ ((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k11_2 /\ ev_x12_2 /\ ((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k11_3 /\ ev_x12_3 /\ ((((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k11_4 /\ ev_x12_4 /\ ((((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k11_5 /\ ev_x12_5 /\ ((((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f12 = 64) \/ (ev_f12 = 65)) /\ (ev_f5 = 31)))) \/ (ev_k11_6 /\ ev_x12_6 /\ ((((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k11_7 /\ ev_x12_7 /\ ((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k11_8 /\ ev_x12_8 /\ ((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))) \/ (ev_k11_9 /\ ev_x12_9 /\ ((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))) \/ (ev_k11_10 /\ ev_x12_10 /\ ((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f10 = 60) \/ (ev_f10 = 61))) \/ (ev_k11_11 /\ ev_x12_11 /\ ((ev_f12 = 64) \/ (ev_f12 = 65)) /\ ((ev_f11 = 62) \/ (ev_f11 = 63))))))
        ev_k12_1 == (ev_k11_1 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_1))
        ev_k12_2 == (ev_k11_2 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_2))
        ev_k12_3 == (ev_k11_3 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_3))
        ev_k12_4 == (ev_k11_4 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_4))
        ev_k12_5 == (ev_k11_5 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_5))
        ev_k12_6 == (ev_k11_6 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_6))
        ev_k12_7 == (ev_k11_7 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_7))
        ev_k12_8 == (ev_k11_8 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_8))
        ev_k12_9 == (ev_k11_9 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_9))
        ev_k12_10 == (ev_k11_10 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_10))
        ev_k12_11 == (ev_k11_11 /\ ~(RemoveConflicts /\ ev_k12_12 /\ ev_x12_11))
        ev_x13_1 == (ev_d13_r /\ ev_d1_r /\ ev_br)
        ev_x13_2 == (ev_d13_r /\ ev_d2_r /\ ev_br)
        ev_x13_3 == ((ev_d13_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d13_r /\ ev_d3_r /\ ev_br))
        ev_x13_4 == (ev_d13_r /\ ev_d4_r /\ ev_br)
        ev_x13_5 == ((ev_d13_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d13_r /\ ev_d5_r /\ ev_br))
        ev_x13_6 == (ev_d13_r /\ ev_d6_r /\ ev_br)
        ev_x13_7 == (ev_d13_r /\ ev_d7_r /\ ev_br)
        ev_x13_8 == (ev_d13_r /\ ev_d8_r /\ ev_br)
        ev_x13_9 == (ev_d13_r /\ ev_d9_r /\ ev_br)
        ev_x13_10 == (ev_d13_r /\ ev_d10_r /\ ev_br)
        ev_x13_11 == (ev_d13_r /\ ev_d11_r /\ ev_br)
        ev_x13_12 == (ev_d13_r /\ ev_d12_r /\ ev_br)
        ev_k13_13 == (((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ~(RemoveConflicts /\ ((ev_k12_1 /\ ev_x13_1 /\ ((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k12_2 /\ ev_x13_2 /\ ((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k12_3 /\ ev_x13_3 /\ ((((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k12_4 /\ ev_x13_4 /\ ((((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k12_5 /\ ev_x13_5 /\ ((((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f13 = 66) \/ (ev_f13 = 67)) /\ (ev_f5 = 31)))) \/ (ev_k12_6 /\ ev_x13_6 /\ ((((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k12_7 /\ ev_x13_7 /\ ((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k12_8 /\ ev_x13_8 /\ ((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))) \/ (ev_k12_9 /\ ev_x13_9 /\ ((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))) \/ (ev_k12_10 /\ ev_x13_10 /\ ((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f10 = 60) \/ (ev_f10 = 61))) \/ (ev_k12_11 /\ ev_x13_11 /\ ((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f11 = 62) \/ (ev_f11 = 63))) \/ (ev_k12_12 /\ ev_x13_12 /\ ((ev_f13 = 66) \/ (ev_f13 = 67)) /\ ((ev_f12 = 64) \/ (ev_f12 = 65))))))
        ev_k13_1 == (ev_k12_1 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_1))
        ev_k13_2 == (ev_k12_2 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_2))
        ev_k13_3 == (ev_k12_3 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_3))
        ev_k13_4 == (ev_k12_4 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_4))
        ev_k13_5 == (ev_k12_5 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_5))
        ev_k13_6 == (ev_k12_6 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_6))
        ev_k13_7 == (ev_k12_7 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_7))
        ev_k13_8 == (ev_k12_8 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_8))
        ev_k13_9 == (ev_k12_9 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_9))
        ev_k13_10 == (ev_k12_10 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_10))
        ev_k13_11 == (ev_k12_11 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_11))
        ev_k13_12 == (ev_k12_12 /\ ~(RemoveConflicts /\ ev_k13_13 /\ ev_x13_12))
        ev_x14_1 == (ev_d14_r /\ ev_d1_r /\ ev_br)
        ev_x14_2 == (ev_d14_r /\ ev_d2_r /\ ev_br)
        ev_x14_3 == ((ev_d14_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d14_r /\ ev_d3_r /\ ev_br))
        ev_x14_4 == (ev_d14_r /\ ev_d4_r /\ ev_br)
        ev_x14_5 == ((ev_d14_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d14_r /\ ev_d5_r /\ ev_br))
        ev_x14_6 == (ev_d14_r /\ ev_d6_r /\ ev_br)
        ev_x14_7 == (ev_d14_r /\ ev_d7_r /\ ev_br)
        ev_x14_8 == (ev_d14_r /\ ev_d8_r /\ ev_br)
        ev_x14_9 == (ev_d14_r /\ ev_d9_r /\ ev_br)
        ev_x14_10 == (ev_d14_r /\ ev_d10_r /\ ev_br)
        ev_x14_11 == (ev_d14_r /\ ev_d11_r /\ ev_br)
        ev_x14_12 == (ev_d14_r /\ ev_d12_r /\ ev_br)
        ev_x14_13 == (ev_d14_r /\ ev_d13_r /\ ev_br)
        ev_k14_14 == (((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ~(RemoveConflicts /\ ((ev_k13_1 /\ ev_x14_1 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k13_2 /\ ev_x14_2 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k13_3 /\ ev_x14_3 /\ ((((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k13_4 /\ ev_x14_4 /\ ((((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k13_5 /\ ev_x14_5 /\ ((((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ (ev_f5 = 31)))) \/ (ev_k13_6 /\ ev_x14_6 /\ ((((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k13_7 /\ ev_x14_7 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k13_8 /\ ev_x14_8 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))) \/ (ev_k13_9 /\ ev_x14_9 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))) \/ (ev_k13_10 /\ ev_x14_10 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f10 = 60) \/ (ev_f10 = 61))) \/ (ev_k13_11 /\ ev_x14_11 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f11 = 62) \/ (ev_f11 = 63))) \/ (ev_k13_12 /\ ev_x14_12 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f12 = 64) \/ (ev_f12 = 65))) \/ (ev_k13_13 /\ ev_x14_13 /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70)) /\ ((ev_f13 = 66) \/ (ev_f13 = 67))))))
        ev_k14_1 == (ev_k13_1 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_1))
        ev_k14_2 == (ev_k13_2 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_2))
        ev_k14_3 == (ev_k13_3 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_3))
        ev_k14_4 == (ev_k13_4 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_4))
        ev_k14_5 == (ev_k13_5 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_5))
        ev_k14_6 == (ev_k13_6 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_6))
        ev_k14_7 == (ev_k13_7 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_7))
        ev_k14_8 == (ev_k13_8 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_8))
        ev_k14_9 == (ev_k13_9 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_9))
        ev_k14_10 == (ev_k13_10 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_10))
        ev_k14_11 == (ev_k13_11 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_11))
        ev_k14_12 == (ev_k13_12 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_12))
        ev_k14_13 == (ev_k13_13 /\ ~(RemoveConflicts /\ ev_k14_14 /\ ev_x14_13))
        ev_x15_1 == ((ev_f15 = 71) /\ ev_d1_r /\ ev_br)
        ev_x15_2 == ((ev_f15 = 71) /\ ev_d2_r /\ ev_br)
        ev_x15_3 == (((ev_f15 = 71) /\ (ev_f3 = 21) /\ ev_b2) \/ ((ev_f15 = 71) /\ ev_d3_r /\ ev_br))
        ev_x15_4 == ((ev_f15 = 71) /\ ev_d4_r /\ ev_br)
        ev_x15_5 == (((ev_f15 = 71) /\ (ev_f5 = 31) /\ ev_b5) \/ ((ev_f15 = 71) /\ ev_d5_r /\ ev_br))
        ev_x15_6 == ((ev_f15 = 71) /\ ev_d6_r /\ ev_br)
        ev_x15_7 == ((ev_f15 = 71) /\ ev_d7_r /\ ev_br)
        ev_x15_8 == ((ev_f15 = 71) /\ ev_d8_r /\ ev_br)
        ev_x15_9 == ((ev_f15 = 71) /\ ev_d9_r /\ ev_br)
        ev_x15_10 == ((ev_f15 = 71) /\ ev_d10_r /\ ev_br)
        ev_x15_11 == ((ev_f15 = 71) /\ ev_d11_r /\ ev_br)
        ev_x15_12 == ((ev_f15 = 71) /\ ev_d12_r /\ ev_br)
        ev_x15_13 == ((ev_f15 = 71) /\ ev_d13_r /\ ev_br)
        ev_x15_14 == ((ev_f15 = 71) /\ ev_d14_r /\ ev_br)
        ev_k15_15 == ((ev_f15 = 71) /\ ~(RemoveConflicts /\ ((ev_k14_1 /\ ev_x15_1 /\ (ev_f15 = 71) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k14_2 /\ ev_x15_2 /\ (ev_f15 = 71) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k14_3 /\ ev_x15_3 /\ (((ev_f15 = 71) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ ((ev_f15 = 71) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k14_4 /\ ev_x15_4 /\ (((ev_f15 = 71) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ ((ev_f15 = 71) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k14_5 /\ ev_x15_5 /\ (((ev_f15 = 71) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ ((ev_f15 = 71) /\ (ev_f5 = 31)))) \/ (ev_k14_6 /\ ev_x15_6 /\ (((ev_f15 = 71) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ ((ev_f15 = 71) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k14_7 /\ ev_x15_7 /\ (ev_f15 = 71) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k14_8 /\ ev_x15_8 /\ (ev_f15 = 71) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))) \/ (ev_k14_9 /\ ev_x15_9 /\ (ev_f15 = 71) /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))) \/ (ev_k14_10 /\ ev_x15_10 /\ (ev_f15 = 71) /\ ((ev_f10 = 60) \/ (ev_f10 = 61))) \/ (ev_k14_11 /\ ev_x15_11 /\ (ev_f15 = 71) /\ ((ev_f11 = 62) \/ (ev_f11 = 63))) \/ (ev_k14_12 /\ ev_x15_12 /\ (ev_f15 = 71) /\ ((ev_f12 = 64) \/ (ev_f12 = 65))) \/ (ev_k14_13 /\ ev_x15_13 /\ (ev_f15 = 71) /\ ((ev_f13 = 66) \/ (ev_f13 = 67))) \/ (ev_k14_14 /\ ev_x15_14 /\ (ev_f15 = 71) /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70))))))
        ev_k15_1 == (ev_k14_1 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_1))
        ev_k15_2 == (ev_k14_2 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_2))
        ev_k15_3 == (ev_k14_3 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_3))
        ev_k15_4 == (ev_k14_4 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_4))
        ev_k15_5 == (ev_k14_5 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_5))
        ev_k15_6 == (ev_k14_6 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_6))
        ev_k15_7 == (ev_k14_7 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_7))
        ev_k15_8 == (ev_k14_8 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_8))
        ev_k15_9 == (ev_k14_9 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_9))
        ev_k15_10 == (ev_k14_10 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_10))
        ev_k15_11 == (ev_k14_11 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_11))
        ev_k15_12 == (ev_k14_12 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_12))
        ev_k15_13 == (ev_k14_13 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_13))
        ev_k15_14 == (ev_k14_14 /\ ~(RemoveConflicts /\ ev_k15_15 /\ ev_x15_14))
        ev_x16_1 == (ev_d16_r /\ ev_d1_r /\ ev_br)
        ev_x16_2 == (ev_d16_r /\ ev_d2_r /\ ev_br)
        ev_x16_3 == ((ev_d16_r /\ (ev_f3 = 21) /\ ev_b2) \/ (ev_d16_r /\ ev_d3_r /\ ev_br))
        ev_x16_4 == (ev_d16_r /\ ev_d4_r /\ ev_br)
        ev_x16_5 == ((ev_d16_r /\ (ev_f5 = 31) /\ ev_b5) \/ (ev_d16_r /\ ev_d5_r /\ ev_br))
        ev_x16_6 == (ev_d16_r /\ ev_d6_r /\ ev_br)
        ev_x16_7 == (ev_d16_r /\ ev_d7_r /\ ev_br)
        ev_x16_8 == (ev_d16_r /\ ev_d8_r /\ ev_br)
        ev_x16_9 == (ev_d16_r /\ ev_d9_r /\ ev_br)
        ev_x16_10 == (ev_d16_r /\ ev_d10_r /\ ev_br)
        ev_x16_11 == (ev_d16_r /\ ev_d11_r /\ ev_br)
        ev_x16_12 == (ev_d16_r /\ ev_d12_r /\ ev_br)
        ev_x16_13 == (ev_d16_r /\ ev_d13_r /\ ev_br)
        ev_x16_14 == (ev_d16_r /\ ev_d14_r /\ ev_br)
        ev_x16_15 == (ev_d16_r /\ (ev_f15 = 71) /\ ev_br)
        ev_k16_16 == (((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ~(RemoveConflicts /\ ((ev_k15_1 /\ ev_x16_1 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k15_2 /\ ev_x16_2 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k15_3 /\ ev_x16_3 /\ ((((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ (((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k15_4 /\ ev_x16_4 /\ ((((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ (((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k15_5 /\ ev_x16_5 /\ ((((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ (((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ (ev_f5 = 31)))) \/ (ev_k15_6 /\ ev_x16_6 /\ ((((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ (((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k15_7 /\ ev_x16_7 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k15_8 /\ ev_x16_8 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))) \/ (ev_k15_9 /\ ev_x16_9 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))) \/ (ev_k15_10 /\ ev_x16_10 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f10 = 60) \/ (ev_f10 = 61))) \/ (ev_k15_11 /\ ev_x16_11 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f11 = 62) \/ (ev_f11 = 63))) \/ (ev_k15_12 /\ ev_x16_12 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f12 = 64) \/ (ev_f12 = 65))) \/ (ev_k15_13 /\ ev_x16_13 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f13 = 66) \/ (ev_f13 = 67))) \/ (ev_k15_14 /\ ev_x16_14 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70))) \/ (ev_k15_15 /\ ev_x16_15 /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75)) /\ (ev_f15 = 71)))))
        ev_k16_1 == (ev_k15_1 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_1))
        ev_k16_2 == (ev_k15_2 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_2))
        ev_k16_3 == (ev_k15_3 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_3))
        ev_k16_4 == (ev_k15_4 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_4))
        ev_k16_5 == (ev_k15_5 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_5))
        ev_k16_6 == (ev_k15_6 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_6))
        ev_k16_7 == (ev_k15_7 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_7))
        ev_k16_8 == (ev_k15_8 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_8))
        ev_k16_9 == (ev_k15_9 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_9))
        ev_k16_10 == (ev_k15_10 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_10))
        ev_k16_11 == (ev_k15_11 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_11))
        ev_k16_12 == (ev_k15_12 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_12))
        ev_k16_13 == (ev_k15_13 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_13))
        ev_k16_14 == (ev_k15_14 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_14))
        ev_k16_15 == (ev_k15_15 /\ ~(RemoveConflicts /\ ev_k16_16 /\ ev_x16_15))
        ev_x17_1 == ((ev_f17 = 76) /\ ev_d1_r /\ ev_br)
        ev_x17_2 == ((ev_f17 = 76) /\ ev_d2_r /\ ev_br)
        ev_x17_3 == (((ev_f17 = 76) /\ (ev_f3 = 21) /\ ev_b2) \/ ((ev_f17 = 76) /\ ev_d3_r /\ ev_br))
        ev_x17_4 == ((ev_f17 = 76) /\ ev_d4_r /\ ev_br)
        ev_x17_5 == (((ev_f17 = 76) /\ (ev_f5 = 31) /\ ev_b5) \/ ((ev_f17 = 76) /\ ev_d5_r /\ ev_br))
        ev_x17_6 == ((ev_f17 = 76) /\ ev_d6_r /\ ev_br)
        ev_x17_7 == ((ev_f17 = 76) /\ ev_d7_r /\ ev_br)
        ev_x17_8 == ((ev_f17 = 76) /\ ev_d8_r /\ ev_br)
        ev_x17_9 == ((ev_f17 = 76) /\ ev_d9_r /\ ev_br)
        ev_x17_10 == ((ev_f17 = 76) /\ ev_d10_r /\ ev_br)
        ev_x17_11 == ((ev_f17 = 76) /\ ev_d11_r /\ ev_br)
        ev_x17_12 == ((ev_f17 = 76) /\ ev_d12_r /\ ev_br)
        ev_x17_13 == ((ev_f17 = 76) /\ ev_d13_r /\ ev_br)
        ev_x17_14 == ((ev_f17 = 76) /\ ev_d14_r /\ ev_br)
        ev_x17_15 == ((ev_f17 = 76) /\ (ev_f15 = 71) /\ ev_br)
        ev_x17_16 == ((ev_f17 = 76) /\ ev_d16_r /\ ev_br)
        ev_k17_17 == ((ev_f17 = 76) /\ ~(RemoveConflicts /\ ((ev_k16_1 /\ ev_x17_1 /\ (ev_f17 = 76) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5) \/ (ev_f1 = 6))) \/ (ev_k16_2 /\ ev_x17_2 /\ (ev_f17 = 76) /\ ((ev_f2 = 7) \/ (ev_f2 = 8) \/ (ev_f2 = 9) \/ (ev_f2 = 10) \/ (ev_f2 = 11) \/ (ev_f2 = 12) \/ (ev_f2 = 13))) \/ (ev_k16_3 /\ ev_x17_3 /\ (((ev_f17 = 76) /\ ((ev_f3 = 14) \/ (ev_f3 = 15) \/ (ev_f3 = 16) \/ (ev_f3 = 17) \/ (ev_f3 = 18) \/ (ev_f3 = 19) \/ (ev_f3 = 20))) \/ ((ev_f17 = 76) /\ ((ev_f3 = 21) \/ (ev_f3 = 22))))) \/ (ev_k16_4 /\ ev_x17_4 /\ (((ev_f17 = 76) /\ ((ev_f4 = 14) \/ (ev_f4 = 15) \/ (ev_f4 = 16) \/ (ev_f4 = 17) \/ (ev_f4 = 18) \/ (ev_f4 = 19) \/ (ev_f4 = 20))) \/ ((ev_f17 = 76) /\ ((ev_f4 = 23) \/ (ev_f4 = 24))))) \/ (ev_k16_5 /\ ev_x17_5 /\ (((ev_f17 = 76) /\ ((ev_f5 = 25) \/ (ev_f5 = 26) \/ (ev_f5 = 27) \/ (ev_f5 = 28) \/ (ev_f5 = 29) \/ (ev_f5 = 30))) \/ ((ev_f17 = 76) /\ (ev_f5 = 31)))) \/ (ev_k16_6 /\ ev_x17_6 /\ (((ev_f17 = 76) /\ ((ev_f6 = 25) \/ (ev_f6 = 26) \/ (ev_f6 = 27) \/ (ev_f6 = 28) \/ (ev_f6 = 29) \/ (ev_f6 = 30))) \/ ((ev_f17 = 76) /\ ((ev_f6 = 32) \/ (ev_f6 = 33) \/ (ev_f6 = 34) \/ (ev_f6 = 35) \/ (ev_f6 = 36))))) \/ (ev_k16_7 /\ ev_x17_7 /\ (ev_f17 = 76) /\ ((ev_f7 = 37) \/ (ev_f7 = 38) \/ (ev_f7 = 39) \/ (ev_f7 = 40) \/ (ev_f7 = 41) \/ (ev_f7 = 42) \/ (ev_f7 = 43) \/ (ev_f7 = 44) \/ (ev_f7 = 45) \/ (ev_f7 = 46) \/ (ev_f7 = 47) \/ (ev_f7 = 48) \/ (ev_f7 = 49) \/ (ev_f7 = 50) \/ (ev_f7 = 51) \/ (ev_f7 = 52))) \/ (ev_k16_8 /\ ev_x17_8 /\ (ev_f17 = 76) /\ ((ev_f8 = 53) \/ (ev_f8 = 54))) \/ (ev_k16_9 /\ ev_x17_9 /\ (ev_f17 = 76) /\ ((ev_f9 = 55) \/ (ev_f9 = 56) \/ (ev_f9 = 57) \/ (ev_f9 = 58) \/ (ev_f9 = 59))) \/ (ev_k16_10 /\ ev_x17_10 /\ (ev_f17 = 76) /\ ((ev_f10 = 60) \/ (ev_f10 = 61))) \/ (ev_k16_11 /\ ev_x17_11 /\ (ev_f17 = 76) /\ ((ev_f11 = 62) \/ (ev_f11 = 63))) \/ (ev_k16_12 /\ ev_x17_12 /\ (ev_f17 = 76) /\ ((ev_f12 = 64) \/ (ev_f12 = 65))) \/ (ev_k16_13 /\ ev_x17_13 /\ (ev_f17 = 76) /\ ((ev_f13 = 66) \/ (ev_f13 = 67))) \/ (ev_k16_14 /\ ev_x17_14 /\ (ev_f17 = 76) /\ ((ev_f14 = 68) \/ (ev_f14 = 69) \/ (ev_f14 = 70))) \/ (ev_k16_15 /\ ev_x17_15 /\ (ev_f17 = 76) /\ (ev_f15 = 71)) \/ (ev_k16_16 /\ ev_x17_16 /\ (ev_f17 = 76) /\ ((ev_f16 = 72) \/ (ev_f16 = 73) \/ (ev_f16 = 74) \/ (ev_f16 = 75))))))
        ev_k17_1 == (ev_k16_1 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_1))
        ev_k17_2 == (ev_k16_2 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_2))
        ev_k17_3 == (ev_k16_3 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_3))
        ev_k17_4 == (ev_k16_4 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_4))
        ev_k17_5 == (ev_k16_5 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_5))
        ev_k17_6 == (ev_k16_6 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_6))
        ev_k17_7 == (ev_k16_7 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_7))
        ev_k17_8 == (ev_k16_8 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_8))
        ev_k17_9 == (ev_k16_9 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_9))
        ev_k17_10 == (ev_k16_10 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_10))
        ev_k17_11 == (ev_k16_11 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_11))
        ev_k17_12 == (ev_k16_12 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_12))
        ev_k17_13 == (ev_k16_13 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_13))
        ev_k17_14 == (ev_k16_14 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_14))
        ev_k17_15 == (ev_k16_15 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_15))
        ev_k17_16 == (ev_k16_16 /\ ~(RemoveConflicts /\ ev_k17_17 /\ ev_x17_16))
    IN  [pick |-> <<(IF ev_k17_1 THEN ev_f1 ELSE 0), (IF ev_k17_2 THEN ev_f2 ELSE 0), (IF ev_k17_3 THEN ev_f3 ELSE 0), (IF ev_k17_4 THEN ev_f4 ELSE 0), (IF ev_k17_5 THEN ev_f5 ELSE 0), (IF ev_k17_6 THEN ev_f6 ELSE 0), (IF ev_k17_7 THEN ev_f7 ELSE 0), (IF ev_k17_8 THEN ev_f8 ELSE 0), (IF ev_k17_9 THEN ev_f9 ELSE 0), (IF ev_k17_10 THEN ev_f10 ELSE 0), (IF ev_k17_11 THEN ev_f11 ELSE 0), (IF ev_k17_12 THEN ev_f12 ELSE 0), (IF ev_k17_13 THEN ev_f13 ELSE 0), (IF ev_k17_14 THEN ev_f14 ELSE 0), (IF ev_k17_15 THEN ev_f15 ELSE 0), (IF ev_k17_16 THEN ev_f16 ELSE 0), (IF ev_k17_17 THEN ev_f17 ELSE 0), 0>>, raise |-> (IF (m.conf.s_Established /\ (VariantTag(e) \in {"Ev_lease_2echeck"})) THEN ev_c37.raise ELSE <<>>) \o (IF (m.conf.s_Established /\ ~((VariantTag(e) \in {"Ev_lease_2echeck"}) /\ ev_c37.holds) /\ ~(VariantTag(e) \in {"Ev_lease_2echeck"}) /\ (VariantTag(e) \in {"Ev_keepalive_2etick"})) THEN ev_c41.raise ELSE <<>>) \o (IF (m.conf.s_MemberActive /\ (VariantTag(e) \in {"Ev_lease_2echeck"})) THEN ev_c72.raise ELSE <<>>), cut |-> ((m.conf.s_Established /\ (VariantTag(e) \in {"Ev_lease_2echeck"}) /\ ev_c37.cut) \/ (m.conf.s_Established /\ ~((VariantTag(e) \in {"Ev_lease_2echeck"}) /\ ev_c37.holds) /\ ~(VariantTag(e) \in {"Ev_lease_2echeck"}) /\ (VariantTag(e) \in {"Ev_keepalive_2etick"}) /\ ev_c41.cut) \/ (m.conf.s_MemberActive /\ (VariantTag(e) \in {"Ev_lease_2echeck"}) /\ ev_c72.cut))]

\* The selection takes a row.
\* @type: $fselection => Bool;
Fires(sel) == sel.pick[1] # 0 \/ sel.pick[2] # 0 \/ sel.pick[3] # 0 \/ sel.pick[4] # 0 \/ sel.pick[5] # 0 \/ sel.pick[6] # 0 \/ sel.pick[7] # 0 \/ sel.pick[8] # 0 \/ sel.pick[9] # 0 \/ sel.pick[10] # 0 \/ sel.pick[11] # 0 \/ sel.pick[12] # 0 \/ sel.pick[13] # 0 \/ sel.pick[14] # 0 \/ sel.pick[15] # 0 \/ sel.pick[16] # 0 \/ sel.pick[17] # 0 \/ sel.pick[18] # 0

\* The rows the selection takes, in the order taken.
\* @type: $fselection => Seq(Int);
Fired(sel) == (IF sel.pick[1] # 0 THEN <<sel.pick[1]>> ELSE <<>>) \o (IF sel.pick[2] # 0 THEN <<sel.pick[2]>> ELSE <<>>) \o (IF sel.pick[3] # 0 THEN <<sel.pick[3]>> ELSE <<>>) \o (IF sel.pick[4] # 0 THEN <<sel.pick[4]>> ELSE <<>>) \o (IF sel.pick[5] # 0 THEN <<sel.pick[5]>> ELSE <<>>) \o (IF sel.pick[6] # 0 THEN <<sel.pick[6]>> ELSE <<>>) \o (IF sel.pick[7] # 0 THEN <<sel.pick[7]>> ELSE <<>>) \o (IF sel.pick[8] # 0 THEN <<sel.pick[8]>> ELSE <<>>) \o (IF sel.pick[9] # 0 THEN <<sel.pick[9]>> ELSE <<>>) \o (IF sel.pick[10] # 0 THEN <<sel.pick[10]>> ELSE <<>>) \o (IF sel.pick[11] # 0 THEN <<sel.pick[11]>> ELSE <<>>) \o (IF sel.pick[12] # 0 THEN <<sel.pick[12]>> ELSE <<>>) \o (IF sel.pick[13] # 0 THEN <<sel.pick[13]>> ELSE <<>>) \o (IF sel.pick[14] # 0 THEN <<sel.pick[14]>> ELSE <<>>) \o (IF sel.pick[15] # 0 THEN <<sel.pick[15]>> ELSE <<>>) \o (IF sel.pick[16] # 0 THEN <<sel.pick[16]>> ELSE <<>>) \o (IF sel.pick[17] # 0 THEN <<sel.pick[17]>> ELSE <<>>) \o (IF sel.pick[18] # 0 THEN <<sel.pick[18]>> ELSE <<>>)

\* The stage ms_xr1 of Microstep.
\* @type: ($fmachine, Bool) => $fmachine;
Microstep_xr1(m, ms_ex19) ==
    IF ms_ex19 THEN [m EXCEPT !.conf.s_Closed = IF ExitOneByOne THEN FALSE ELSE @] ELSE m

\* The stage ms_xr2 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr2(ms_ex18, ms_xr1) ==
    IF ms_ex18 THEN [ms_xr1 EXCEPT !.conf.s_MemberExpired = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr1

\* The stage ms_xr3 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr3(ms_ex17, ms_xr2) ==
    IF ms_ex17 THEN [RunBlock("onexit MemberActive", ms_xr2) EXCEPT !.conf.s_MemberActive = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr2

\* The stage ms_xr4 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr4(ms_ex16, ms_xr3) ==
    IF ms_ex16 THEN [ms_xr3 EXCEPT !.conf.s_GroupStopped = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr3

\* The stage ms_xr5 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr5(ms_ex15, ms_xr4) ==
    IF ms_ex15 THEN [RunBlock("onexit GroupRunning", ms_xr4) EXCEPT !.conf.s_GroupRunning = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr4

\* The stage ms_xr6 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr6(ms_ex14, ms_xr5) ==
    IF ms_ex14 THEN [ms_xr5 EXCEPT !.conf.s_GroupOpening = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr5

\* The stage ms_xr7 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr7(ms_ex13, ms_xr6) ==
    IF ms_ex13 THEN [ms_xr6 EXCEPT !.conf.s_Held = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr6

\* The stage ms_xr8 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr8(ms_ex12, ms_xr7) ==
    IF ms_ex12 THEN [RunBlock("onexit Backoff", ms_xr7) EXCEPT !.conf.s_Backoff = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr7

\* The stage ms_xr9 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr9(ms_ex11, ms_xr8) ==
    IF ms_ex11 THEN [ms_xr8 EXCEPT !.conf.s_Departing = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr8

\* The stage ms_xr10 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr10(ms_ex10, ms_xr9) ==
    IF ms_ex10 THEN [ms_xr9 EXCEPT !.conf.s_Released = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr9

\* The stage ms_xr11 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr11(ms_ex9, ms_xr10) ==
    IF ms_ex9 THEN [RunBlock("onexit Closing", ms_xr10) EXCEPT !.conf.s_Closing = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr10

\* The stage ms_xr12 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr12(ms_ex8, ms_xr11) ==
    IF ms_ex8 THEN [RunBlock("onexit Established", ms_xr11) EXCEPT !.conf.s_Established = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr11

\* The stage ms_xr13 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr13(ms_ex7, ms_xr12) ==
    IF ms_ex7 THEN [RunBlock("onexit SentInitAck", ms_xr12) EXCEPT !.conf.s_SentInitAck = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr12

\* The stage ms_xr14 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr14(ms_ex6, ms_xr13) ==
    IF ms_ex6 THEN [RunBlock("onexit AwaitingInitSyn", ms_xr13) EXCEPT !.conf.s_AwaitingInitSyn = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr13

\* The stage ms_xr15 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr15(ms_ex5, ms_xr14) ==
    IF ms_ex5 THEN [RunBlock("onexit Accepting", ms_xr14) EXCEPT !.conf.s_Accepting = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr14

\* The stage ms_xr16 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr16(ms_ex4, ms_xr15) ==
    IF ms_ex4 THEN [RunBlock("onexit GotInitAck", ms_xr15) EXCEPT !.conf.s_GotInitAck = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr15

\* The stage ms_xr17 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr17(ms_ex3, ms_xr16) ==
    IF ms_ex3 THEN [RunBlock("onexit SentInitSyn", ms_xr16) EXCEPT !.conf.s_SentInitSyn = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr16

\* The stage ms_xr18 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr18(ms_ex2, ms_xr17) ==
    IF ms_ex2 THEN [RunBlock("onexit Opening", ms_xr17) EXCEPT !.conf.s_Opening = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr17

\* The stage ms_xr19 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr19(ms_ex1, ms_xr18) ==
    IF ms_ex1 THEN [RunBlock("onexit Dialing", ms_xr18) EXCEPT !.conf.s_Dialing = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr18

\* The stage ms_xr20 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr20(ms_ex0, ms_xr19) ==
    IF ms_ex0 THEN [ms_xr19 EXCEPT !.conf.s_Idle = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr19

\* The stage ms_xo1 of Microstep.
\* @type: ($fmachine, Bool) => $fmachine;
Microstep_xo1(m, ms_ex0) ==
    IF ms_ex0 THEN [m EXCEPT !.conf.s_Idle = IF ExitOneByOne THEN FALSE ELSE @] ELSE m

\* The stage ms_xo2 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo2(ms_ex1, ms_xo1) ==
    IF ms_ex1 THEN [RunBlock("onexit Dialing", ms_xo1) EXCEPT !.conf.s_Dialing = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo1

\* The stage ms_xo3 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo3(ms_ex2, ms_xo2) ==
    IF ms_ex2 THEN [RunBlock("onexit Opening", ms_xo2) EXCEPT !.conf.s_Opening = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo2

\* The stage ms_xo4 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo4(ms_ex3, ms_xo3) ==
    IF ms_ex3 THEN [RunBlock("onexit SentInitSyn", ms_xo3) EXCEPT !.conf.s_SentInitSyn = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo3

\* The stage ms_xo5 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo5(ms_ex4, ms_xo4) ==
    IF ms_ex4 THEN [RunBlock("onexit GotInitAck", ms_xo4) EXCEPT !.conf.s_GotInitAck = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo4

\* The stage ms_xo6 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo6(ms_ex5, ms_xo5) ==
    IF ms_ex5 THEN [RunBlock("onexit Accepting", ms_xo5) EXCEPT !.conf.s_Accepting = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo5

\* The stage ms_xo7 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo7(ms_ex6, ms_xo6) ==
    IF ms_ex6 THEN [RunBlock("onexit AwaitingInitSyn", ms_xo6) EXCEPT !.conf.s_AwaitingInitSyn = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo6

\* The stage ms_xo8 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo8(ms_ex7, ms_xo7) ==
    IF ms_ex7 THEN [RunBlock("onexit SentInitAck", ms_xo7) EXCEPT !.conf.s_SentInitAck = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo7

\* The stage ms_xo9 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo9(ms_ex8, ms_xo8) ==
    IF ms_ex8 THEN [RunBlock("onexit Established", ms_xo8) EXCEPT !.conf.s_Established = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo8

\* The stage ms_xo10 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo10(ms_ex9, ms_xo9) ==
    IF ms_ex9 THEN [RunBlock("onexit Closing", ms_xo9) EXCEPT !.conf.s_Closing = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo9

\* The stage ms_xo11 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo11(ms_ex10, ms_xo10) ==
    IF ms_ex10 THEN [ms_xo10 EXCEPT !.conf.s_Released = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo10

\* The stage ms_xo12 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo12(ms_ex11, ms_xo11) ==
    IF ms_ex11 THEN [ms_xo11 EXCEPT !.conf.s_Departing = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo11

\* The stage ms_xo13 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo13(ms_ex12, ms_xo12) ==
    IF ms_ex12 THEN [RunBlock("onexit Backoff", ms_xo12) EXCEPT !.conf.s_Backoff = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo12

\* The stage ms_xo14 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo14(ms_ex13, ms_xo13) ==
    IF ms_ex13 THEN [ms_xo13 EXCEPT !.conf.s_Held = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo13

\* The stage ms_xo15 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo15(ms_ex14, ms_xo14) ==
    IF ms_ex14 THEN [ms_xo14 EXCEPT !.conf.s_GroupOpening = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo14

\* The stage ms_xo16 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo16(ms_ex15, ms_xo15) ==
    IF ms_ex15 THEN [RunBlock("onexit GroupRunning", ms_xo15) EXCEPT !.conf.s_GroupRunning = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo15

\* The stage ms_xo17 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo17(ms_ex16, ms_xo16) ==
    IF ms_ex16 THEN [ms_xo16 EXCEPT !.conf.s_GroupStopped = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo16

\* The stage ms_xo18 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo18(ms_ex17, ms_xo17) ==
    IF ms_ex17 THEN [RunBlock("onexit MemberActive", ms_xo17) EXCEPT !.conf.s_MemberActive = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo17

\* The stage ms_xo19 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo19(ms_ex18, ms_xo18) ==
    IF ms_ex18 THEN [ms_xo18 EXCEPT !.conf.s_MemberExpired = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo18

\* The stage ms_xo20 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo20(ms_ex19, ms_xo19) ==
    IF ms_ex19 THEN [ms_xo19 EXCEPT !.conf.s_Closed = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo19

\* The stage ms_left of Microstep.
\* @type: (Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, $fmachine) => $fmachine;
Microstep_left(ms_ex0, ms_ex1, ms_ex2, ms_ex3, ms_ex4, ms_ex5, ms_ex6, ms_ex7, ms_ex8, ms_ex9, ms_ex10, ms_ex11, ms_ex12, ms_ex13, ms_ex14, ms_ex15, ms_ex16, ms_ex17, ms_ex18, ms_ex19, ms_exited) ==
    [ms_exited EXCEPT !.conf.s_Idle = @ /\ ~ms_ex0, !.conf.s_Dialing = @ /\ ~ms_ex1, !.conf.s_Opening = @ /\ ~ms_ex2, !.conf.s_SentInitSyn = @ /\ ~ms_ex3, !.conf.s_GotInitAck = @ /\ ~ms_ex4, !.conf.s_Accepting = @ /\ ~ms_ex5, !.conf.s_AwaitingInitSyn = @ /\ ~ms_ex6, !.conf.s_SentInitAck = @ /\ ~ms_ex7, !.conf.s_Established = @ /\ ~ms_ex8, !.conf.s_Closing = @ /\ ~ms_ex9, !.conf.s_Released = @ /\ ~ms_ex10, !.conf.s_Departing = @ /\ ~ms_ex11, !.conf.s_Backoff = @ /\ ~ms_ex12, !.conf.s_Held = @ /\ ~ms_ex13, !.conf.s_GroupOpening = @ /\ ~ms_ex14, !.conf.s_GroupRunning = @ /\ ~ms_ex15, !.conf.s_GroupStopped = @ /\ ~ms_ex16, !.conf.s_MemberActive = @ /\ ~ms_ex17, !.conf.s_MemberExpired = @ /\ ~ms_ex18, !.conf.s_Closed = @ /\ ~ms_ex19]

\* The stage ms_c1 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c1(sel, ms_left) ==
    IF sel.pick[1] = 5 THEN RunBlock("states.Idle.transitions[4]", ms_left) ELSE ms_left

\* The stage ms_c2 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c2(sel, ms_c1) ==
    IF sel.pick[2] = 8 THEN RunBlock("states.Dialing.transitions[1]", ms_c1) ELSE (IF sel.pick[2] = 11 THEN RunBlock("states.Dialing.transitions[4]", ms_c1) ELSE (IF sel.pick[2] = 13 THEN RunBlock("states.Dialing.transitions[6]", ms_c1) ELSE ms_c1))

\* The stage ms_c3 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c3(sel, ms_c2) ==
    IF sel.pick[3] = 14 THEN RunBlock("states.Opening.transitions[0]", ms_c2) ELSE (IF sel.pick[3] = 15 THEN RunBlock("states.Opening.transitions[1]", ms_c2) ELSE (IF sel.pick[3] = 16 THEN RunBlock("states.Opening.transitions[2]", ms_c2) ELSE (IF sel.pick[3] = 17 THEN RunBlock("states.Opening.transitions[3]", ms_c2) ELSE (IF sel.pick[3] = 20 THEN RunBlock("states.Opening.transitions[6]", ms_c2) ELSE (IF sel.pick[3] = 22 THEN RunBlock("states.SentInitSyn.transitions[1]", ms_c2) ELSE ms_c2)))))

\* The stage ms_c4 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c4(sel, ms_c3) ==
    IF sel.pick[4] = 14 THEN RunBlock("states.Opening.transitions[0]", ms_c3) ELSE (IF sel.pick[4] = 15 THEN RunBlock("states.Opening.transitions[1]", ms_c3) ELSE (IF sel.pick[4] = 16 THEN RunBlock("states.Opening.transitions[2]", ms_c3) ELSE (IF sel.pick[4] = 17 THEN RunBlock("states.Opening.transitions[3]", ms_c3) ELSE (IF sel.pick[4] = 20 THEN RunBlock("states.Opening.transitions[6]", ms_c3) ELSE (IF sel.pick[4] = 24 THEN RunBlock("states.GotInitAck.transitions[1]", ms_c3) ELSE ms_c3)))))

\* The stage ms_c5 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c5(sel, ms_c4) ==
    IF sel.pick[5] = 26 THEN RunBlock("states.Accepting.transitions[1]", ms_c4) ELSE (IF sel.pick[5] = 27 THEN RunBlock("states.Accepting.transitions[2]", ms_c4) ELSE (IF sel.pick[5] = 30 THEN RunBlock("states.Accepting.transitions[5]", ms_c4) ELSE ms_c4))

\* The stage ms_c6 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c6(sel, ms_c5) ==
    IF sel.pick[6] = 26 THEN RunBlock("states.Accepting.transitions[1]", ms_c5) ELSE (IF sel.pick[6] = 27 THEN RunBlock("states.Accepting.transitions[2]", ms_c5) ELSE (IF sel.pick[6] = 30 THEN RunBlock("states.Accepting.transitions[5]", ms_c5) ELSE (IF sel.pick[6] = 32 THEN RunBlock("states.SentInitAck.transitions[0]", ms_c5) ELSE (IF sel.pick[6] = 33 THEN RunBlock("states.SentInitAck.transitions[1]", ms_c5) ELSE (IF sel.pick[6] = 34 THEN RunBlock("states.SentInitAck.transitions[2]", ms_c5) ELSE (IF sel.pick[6] = 35 THEN RunBlock("states.SentInitAck.transitions[3]", ms_c5) ELSE (IF sel.pick[6] = 36 THEN RunBlock("states.SentInitAck.transitions[4]", ms_c5) ELSE ms_c5)))))))

\* The stage ms_c7 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c7(sel, ms_c6) ==
    IF sel.pick[7] = 37 THEN RunBlock("states.Established.transitions[0]", ms_c6) ELSE (IF sel.pick[7] = 38 THEN RunBlock("states.Established.transitions[1]", ms_c6) ELSE (IF sel.pick[7] = 39 THEN RunBlock("states.Established.transitions[2]", ms_c6) ELSE (IF sel.pick[7] = 40 THEN RunBlock("states.Established.transitions[3]", ms_c6) ELSE (IF sel.pick[7] = 41 THEN RunBlock("states.Established.transitions[4]", ms_c6) ELSE (IF sel.pick[7] = 42 THEN RunBlock("states.Established.transitions[5]", ms_c6) ELSE (IF sel.pick[7] = 43 THEN RunBlock("states.Established.transitions[6]", ms_c6) ELSE (IF sel.pick[7] = 44 THEN RunBlock("states.Established.transitions[7]", ms_c6) ELSE (IF sel.pick[7] = 47 THEN RunBlock("states.Established.transitions[10]", ms_c6) ELSE (IF sel.pick[7] = 48 THEN RunBlock("states.Established.transitions[11]", ms_c6) ELSE (IF sel.pick[7] = 49 THEN RunBlock("states.Established.transitions[12]", ms_c6) ELSE (IF sel.pick[7] = 50 THEN RunBlock("states.Established.transitions[13]", ms_c6) ELSE (IF sel.pick[7] = 51 THEN RunBlock("states.Established.transitions[14]", ms_c6) ELSE (IF sel.pick[7] = 52 THEN RunBlock("states.Established.transitions[15]", ms_c6) ELSE ms_c6)))))))))))))

\* The stage ms_c9 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c9(sel, ms_c7) ==
    IF sel.pick[9] = 57 THEN RunBlock("states.Released.transitions[2]", ms_c7) ELSE ms_c7

\* The stage ms_c14 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c14(sel, ms_c9) ==
    IF sel.pick[14] = 68 THEN RunBlock("states.GroupRunning.transitions[0]", ms_c9) ELSE ms_c9

\* The stage ms_c16 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c16(sel, ms_c14) ==
    IF sel.pick[16] = 72 THEN RunBlock("states.MemberActive.transitions[0]", ms_c14) ELSE ms_c14

\* The stage ms_nd1 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd1(sel, ms_fired) ==
    LET ms_nd1a == [ms_fired EXCEPT !.conf.s_Idle = TRUE]
    IN  IF (sel.pick[17] = 76) THEN ms_nd1a ELSE ms_fired

\* The stage ms_nd2 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd2(ms_fr1, ms_nd1) ==
    LET ms_nd2a == [ms_nd1 EXCEPT !.conf.s_Dialing = TRUE]
        ms_nd2b == RunBlock("onentry Dialing", ms_nd2a)
    IN  IF ms_fr1 THEN ms_nd2b ELSE ms_nd1

\* The stage ms_nd3 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd3(ms_in2, ms_nd2) ==
    LET ms_nd3a == [ms_nd2 EXCEPT !.conf.s_Opening = TRUE]
        ms_nd3b == RunBlock("onentry Opening", ms_nd3a)
    IN  IF ms_in2 THEN ms_nd3b ELSE ms_nd2

\* The stage ms_nd4 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd4(sel, ms_nd3) ==
    LET ms_nd4a == [ms_nd3 EXCEPT !.conf.s_SentInitSyn = TRUE]
        ms_nd4b == RunBlock("onentry SentInitSyn", ms_nd4a)
    IN  IF (sel.pick[2] = 7) THEN ms_nd4b ELSE ms_nd3

\* The stage ms_nd5 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd5(sel, ms_nd4) ==
    LET ms_nd5a == [ms_nd4 EXCEPT !.conf.s_GotInitAck = TRUE]
        ms_nd5b == RunBlock("onentry GotInitAck", ms_nd5a)
    IN  IF (sel.pick[3] = 21) THEN ms_nd5b ELSE ms_nd4

\* The stage ms_nd6 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd6(ms_in5, ms_nd5) ==
    LET ms_nd6a == [ms_nd5 EXCEPT !.conf.s_Accepting = TRUE]
        ms_nd6b == RunBlock("onentry Accepting", ms_nd6a)
    IN  IF ms_in5 THEN ms_nd6b ELSE ms_nd5

\* The stage ms_nd7 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd7(sel, ms_nd6) ==
    LET ms_nd7a == [ms_nd6 EXCEPT !.conf.s_AwaitingInitSyn = TRUE]
        ms_nd7b == RunBlock("onentry AwaitingInitSyn", ms_nd7a)
    IN  IF (sel.pick[1] = 2) THEN ms_nd7b ELSE ms_nd6

\* The stage ms_nd8 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd8(sel, ms_nd7) ==
    LET ms_nd8a == [ms_nd7 EXCEPT !.conf.s_SentInitAck = TRUE]
        ms_nd8b == RunBlock("onentry SentInitAck", ms_nd8a)
    IN  IF (sel.pick[5] = 31) THEN ms_nd8b ELSE ms_nd7

\* The stage ms_nd9 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd9(ms_fr8, ms_nd8) ==
    LET ms_nd9a == [ms_nd8 EXCEPT !.conf.s_Established = TRUE]
        ms_nd9b == RunBlock("onentry Established", ms_nd9a)
    IN  IF ms_fr8 THEN ms_nd9b ELSE ms_nd8

\* The stage ms_nd10 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd10(ms_fr9, ms_nd9) ==
    LET ms_nd10a == [ms_nd9 EXCEPT !.conf.s_Closing = TRUE]
        ms_nd10b == RunBlock("onentry Closing", ms_nd10a)
    IN  IF ms_fr9 THEN ms_nd10b ELSE ms_nd9

\* The stage ms_nd11 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd11(ms_fr10, ms_nd10) ==
    LET ms_nd11a == [ms_nd10 EXCEPT !.conf.s_Released = TRUE]
        ms_nd11b == RunBlock("onentry Released", ms_nd11a)
    IN  IF ms_fr10 THEN ms_nd11b ELSE ms_nd10

\* The stage ms_nd12 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd12(ms_fr11, ms_nd11) ==
    LET ms_nd12a == [ms_nd11 EXCEPT !.conf.s_Departing = TRUE]
        ms_nd12b == RunBlock("onentry Departing", ms_nd12a)
    IN  IF ms_fr11 THEN ms_nd12b ELSE ms_nd11

\* The stage ms_nd13 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd13(ms_fr12, ms_nd12) ==
    LET ms_nd13a == [ms_nd12 EXCEPT !.conf.s_Backoff = TRUE]
        ms_nd13b == RunBlock("onentry Backoff", ms_nd13a)
    IN  IF ms_fr12 THEN ms_nd13b ELSE ms_nd12

\* The stage ms_nd14 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd14(ms_fr13, ms_nd13) ==
    LET ms_nd14a == [ms_nd13 EXCEPT !.conf.s_Held = TRUE]
    IN  IF ms_fr13 THEN ms_nd14a ELSE ms_nd13

\* The stage ms_nd15 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd15(sel, ms_nd14) ==
    LET ms_nd15a == [ms_nd14 EXCEPT !.conf.s_GroupOpening = TRUE]
        ms_nd15b == RunBlock("onentry GroupOpening", ms_nd15a)
    IN  IF (sel.pick[1] = 3) THEN ms_nd15b ELSE ms_nd14

\* The stage ms_nd16 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd16(sel, ms_nd15) ==
    LET ms_nd16a == [ms_nd15 EXCEPT !.conf.s_GroupRunning = TRUE]
        ms_nd16b == RunBlock("onentry GroupRunning", ms_nd16a)
    IN  IF (sel.pick[13] = 66) THEN ms_nd16b ELSE ms_nd15

\* The stage ms_nd17 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd17(ms_fr16, ms_nd16) ==
    LET ms_nd17a == [ms_nd16 EXCEPT !.conf.s_GroupStopped = TRUE]
        ms_nd17b == RunBlock("onentry GroupStopped", ms_nd17a)
    IN  IF ms_fr16 THEN ms_nd17b ELSE ms_nd16

\* The stage ms_nd18 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd18(ms_fr17, ms_nd17) ==
    LET ms_nd18a == [ms_nd17 EXCEPT !.conf.s_MemberActive = TRUE]
        ms_nd18b == RunBlock("onentry MemberActive", ms_nd18a)
    IN  IF ms_fr17 THEN ms_nd18b ELSE ms_nd17

\* The stage ms_nd19 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd19(ms_fr18, ms_nd18) ==
    LET ms_nd19a == [ms_nd18 EXCEPT !.conf.s_MemberExpired = TRUE]
        ms_nd19b == RunBlock("onentry MemberExpired", ms_nd19a)
    IN  IF ms_fr18 THEN ms_nd19b ELSE ms_nd18

\* The stage ms_nd20 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd20(ms_fr19, ms_nd19) ==
    LET ms_nd20a == [ms_nd19 EXCEPT !.conf.s_Closed = TRUE]
        ms_nd20e == [ms_nd20a EXCEPT !.phase = "exit"]
    IN  IF ms_fr19 THEN ms_nd20e ELSE ms_nd19

\* The stage ms_nr1 of Microstep.
\* @type: ($fmachine, Bool) => $fmachine;
Microstep_nr1(ms_fired, ms_fr19) ==
    LET ms_nr1a == [ms_fired EXCEPT !.conf.s_Closed = TRUE]
        ms_nr1e == [ms_nr1a EXCEPT !.phase = "exit"]
    IN  IF ms_fr19 THEN ms_nr1e ELSE ms_fired

\* The stage ms_nr2 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr2(ms_fr18, ms_nr1) ==
    LET ms_nr2a == [ms_nr1 EXCEPT !.conf.s_MemberExpired = TRUE]
        ms_nr2b == RunBlock("onentry MemberExpired", ms_nr2a)
    IN  IF ms_fr18 THEN ms_nr2b ELSE ms_nr1

\* The stage ms_nr3 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr3(ms_fr17, ms_nr2) ==
    LET ms_nr3a == [ms_nr2 EXCEPT !.conf.s_MemberActive = TRUE]
        ms_nr3b == RunBlock("onentry MemberActive", ms_nr3a)
    IN  IF ms_fr17 THEN ms_nr3b ELSE ms_nr2

\* The stage ms_nr4 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr4(ms_fr16, ms_nr3) ==
    LET ms_nr4a == [ms_nr3 EXCEPT !.conf.s_GroupStopped = TRUE]
        ms_nr4b == RunBlock("onentry GroupStopped", ms_nr4a)
    IN  IF ms_fr16 THEN ms_nr4b ELSE ms_nr3

\* The stage ms_nr5 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr5(sel, ms_nr4) ==
    LET ms_nr5a == [ms_nr4 EXCEPT !.conf.s_GroupRunning = TRUE]
        ms_nr5b == RunBlock("onentry GroupRunning", ms_nr5a)
    IN  IF (sel.pick[13] = 66) THEN ms_nr5b ELSE ms_nr4

\* The stage ms_nr6 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr6(sel, ms_nr5) ==
    LET ms_nr6a == [ms_nr5 EXCEPT !.conf.s_GroupOpening = TRUE]
        ms_nr6b == RunBlock("onentry GroupOpening", ms_nr6a)
    IN  IF (sel.pick[1] = 3) THEN ms_nr6b ELSE ms_nr5

\* The stage ms_nr7 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr7(ms_fr13, ms_nr6) ==
    LET ms_nr7a == [ms_nr6 EXCEPT !.conf.s_Held = TRUE]
    IN  IF ms_fr13 THEN ms_nr7a ELSE ms_nr6

\* The stage ms_nr8 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr8(ms_fr12, ms_nr7) ==
    LET ms_nr8a == [ms_nr7 EXCEPT !.conf.s_Backoff = TRUE]
        ms_nr8b == RunBlock("onentry Backoff", ms_nr8a)
    IN  IF ms_fr12 THEN ms_nr8b ELSE ms_nr7

\* The stage ms_nr9 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr9(ms_fr11, ms_nr8) ==
    LET ms_nr9a == [ms_nr8 EXCEPT !.conf.s_Departing = TRUE]
        ms_nr9b == RunBlock("onentry Departing", ms_nr9a)
    IN  IF ms_fr11 THEN ms_nr9b ELSE ms_nr8

\* The stage ms_nr10 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr10(ms_fr10, ms_nr9) ==
    LET ms_nr10a == [ms_nr9 EXCEPT !.conf.s_Released = TRUE]
        ms_nr10b == RunBlock("onentry Released", ms_nr10a)
    IN  IF ms_fr10 THEN ms_nr10b ELSE ms_nr9

\* The stage ms_nr11 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr11(ms_fr9, ms_nr10) ==
    LET ms_nr11a == [ms_nr10 EXCEPT !.conf.s_Closing = TRUE]
        ms_nr11b == RunBlock("onentry Closing", ms_nr11a)
    IN  IF ms_fr9 THEN ms_nr11b ELSE ms_nr10

\* The stage ms_nr12 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr12(ms_fr8, ms_nr11) ==
    LET ms_nr12a == [ms_nr11 EXCEPT !.conf.s_Established = TRUE]
        ms_nr12b == RunBlock("onentry Established", ms_nr12a)
    IN  IF ms_fr8 THEN ms_nr12b ELSE ms_nr11

\* The stage ms_nr13 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr13(sel, ms_nr12) ==
    LET ms_nr13a == [ms_nr12 EXCEPT !.conf.s_SentInitAck = TRUE]
        ms_nr13b == RunBlock("onentry SentInitAck", ms_nr13a)
    IN  IF (sel.pick[5] = 31) THEN ms_nr13b ELSE ms_nr12

\* The stage ms_nr14 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr14(sel, ms_nr13) ==
    LET ms_nr14a == [ms_nr13 EXCEPT !.conf.s_AwaitingInitSyn = TRUE]
        ms_nr14b == RunBlock("onentry AwaitingInitSyn", ms_nr14a)
    IN  IF (sel.pick[1] = 2) THEN ms_nr14b ELSE ms_nr13

\* The stage ms_nr15 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr15(ms_in5, ms_nr14) ==
    LET ms_nr15a == [ms_nr14 EXCEPT !.conf.s_Accepting = TRUE]
        ms_nr15b == RunBlock("onentry Accepting", ms_nr15a)
    IN  IF ms_in5 THEN ms_nr15b ELSE ms_nr14

\* The stage ms_nr16 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr16(sel, ms_nr15) ==
    LET ms_nr16a == [ms_nr15 EXCEPT !.conf.s_GotInitAck = TRUE]
        ms_nr16b == RunBlock("onentry GotInitAck", ms_nr16a)
    IN  IF (sel.pick[3] = 21) THEN ms_nr16b ELSE ms_nr15

\* The stage ms_nr17 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr17(sel, ms_nr16) ==
    LET ms_nr17a == [ms_nr16 EXCEPT !.conf.s_SentInitSyn = TRUE]
        ms_nr17b == RunBlock("onentry SentInitSyn", ms_nr17a)
    IN  IF (sel.pick[2] = 7) THEN ms_nr17b ELSE ms_nr16

\* The stage ms_nr18 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr18(ms_in2, ms_nr17) ==
    LET ms_nr18a == [ms_nr17 EXCEPT !.conf.s_Opening = TRUE]
        ms_nr18b == RunBlock("onentry Opening", ms_nr18a)
    IN  IF ms_in2 THEN ms_nr18b ELSE ms_nr17

\* The stage ms_nr19 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr19(ms_fr1, ms_nr18) ==
    LET ms_nr19a == [ms_nr18 EXCEPT !.conf.s_Dialing = TRUE]
        ms_nr19b == RunBlock("onentry Dialing", ms_nr19a)
    IN  IF ms_fr1 THEN ms_nr19b ELSE ms_nr18

\* The stage ms_nr20 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr20(sel, ms_nr19) ==
    LET ms_nr20a == [ms_nr19 EXCEPT !.conf.s_Idle = TRUE]
    IN  IF (sel.pick[17] = 76) THEN ms_nr20a ELSE ms_nr19

\* AppendixD.tla's Microstep.
\* @type: ($fselection, $fmachine) => $fresult;
Microstep(sel, m) ==
    LET ms_d1_r == ((sel.pick[1] = 1) \/ (sel.pick[1] = 2) \/ (sel.pick[1] = 3) \/ (sel.pick[1] = 4) \/ (sel.pick[1] = 5) \/ (sel.pick[1] = 6))
        ms_d2_r == ((sel.pick[2] = 7) \/ (sel.pick[2] = 9) \/ (sel.pick[2] = 10) \/ (sel.pick[2] = 11) \/ (sel.pick[2] = 12) \/ (sel.pick[2] = 13))
        ms_d3_r == ((sel.pick[3] = 14) \/ (sel.pick[3] = 15) \/ (sel.pick[3] = 16) \/ (sel.pick[3] = 17) \/ (sel.pick[3] = 18) \/ (sel.pick[3] = 19) \/ (sel.pick[3] = 20) \/ (sel.pick[3] = 22))
        ms_d4_r == ((sel.pick[4] = 14) \/ (sel.pick[4] = 15) \/ (sel.pick[4] = 16) \/ (sel.pick[4] = 17) \/ (sel.pick[4] = 18) \/ (sel.pick[4] = 19) \/ (sel.pick[4] = 20) \/ (sel.pick[4] = 23) \/ (sel.pick[4] = 24))
        ms_d5_r == ((sel.pick[5] = 25) \/ (sel.pick[5] = 26) \/ (sel.pick[5] = 27) \/ (sel.pick[5] = 28) \/ (sel.pick[5] = 29) \/ (sel.pick[5] = 30))
        ms_d6_r == ((sel.pick[6] = 25) \/ (sel.pick[6] = 26) \/ (sel.pick[6] = 27) \/ (sel.pick[6] = 28) \/ (sel.pick[6] = 29) \/ (sel.pick[6] = 30) \/ (sel.pick[6] = 32) \/ (sel.pick[6] = 33) \/ (sel.pick[6] = 34) \/ (sel.pick[6] = 35) \/ (sel.pick[6] = 36))
        ms_d7_r == ((sel.pick[7] = 38) \/ (sel.pick[7] = 39) \/ (sel.pick[7] = 40) \/ (sel.pick[7] = 43) \/ (sel.pick[7] = 44) \/ (sel.pick[7] = 45) \/ (sel.pick[7] = 46) \/ (sel.pick[7] = 47) \/ (sel.pick[7] = 48) \/ (sel.pick[7] = 49) \/ (sel.pick[7] = 50) \/ (sel.pick[7] = 51) \/ (sel.pick[7] = 52))
        ms_d8_r == ((sel.pick[8] = 53) \/ (sel.pick[8] = 54))
        ms_d9_r == ((sel.pick[9] = 55) \/ (sel.pick[9] = 56) \/ (sel.pick[9] = 57) \/ (sel.pick[9] = 58) \/ (sel.pick[9] = 59))
        ms_d10_r == ((sel.pick[10] = 60) \/ (sel.pick[10] = 61))
        ms_d11_r == ((sel.pick[11] = 62) \/ (sel.pick[11] = 63))
        ms_d12_r == ((sel.pick[12] = 64) \/ (sel.pick[12] = 65))
        ms_d13_r == ((sel.pick[13] = 66) \/ (sel.pick[13] = 67))
        ms_d14_r == ((sel.pick[14] = 69) \/ (sel.pick[14] = 70))
        ms_d16_r == ((sel.pick[16] = 73) \/ (sel.pick[16] = 74) \/ (sel.pick[16] = 75))
        ms_ex0 == (m.conf.s_Idle /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex1 == (m.conf.s_Dialing /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex2 == (m.conf.s_Opening /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex3 == (m.conf.s_SentInitSyn /\ (ms_d1_r \/ ms_d2_r \/ (sel.pick[3] = 21) \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex4 == (m.conf.s_GotInitAck /\ (ms_d1_r \/ ms_d2_r \/ (sel.pick[3] = 21) \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex5 == (m.conf.s_Accepting /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex6 == (m.conf.s_AwaitingInitSyn /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ (sel.pick[5] = 31) \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex7 == (m.conf.s_SentInitAck /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ (sel.pick[5] = 31) \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex8 == (m.conf.s_Established /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex9 == (m.conf.s_Closing /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex10 == (m.conf.s_Released /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex11 == (m.conf.s_Departing /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex12 == (m.conf.s_Backoff /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex13 == (m.conf.s_Held /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex14 == (m.conf.s_GroupOpening /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex15 == (m.conf.s_GroupRunning /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex16 == (m.conf.s_GroupStopped /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex17 == (m.conf.s_MemberActive /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex18 == (m.conf.s_MemberExpired /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_ex19 == (m.conf.s_Closed /\ (ms_d1_r \/ ms_d2_r \/ ms_d3_r \/ ms_d4_r \/ ms_d5_r \/ ms_d6_r \/ ms_d7_r \/ ms_d8_r \/ ms_d9_r \/ ms_d10_r \/ ms_d11_r \/ ms_d12_r \/ ms_d13_r \/ ms_d14_r \/ (sel.pick[15] = 71) \/ ms_d16_r \/ (sel.pick[17] = 76)))
        ms_xr1 == Microstep_xr1(m, ms_ex19)
        ms_xr2 == Microstep_xr2(ms_ex18, ms_xr1)
        ms_xr3 == Microstep_xr3(ms_ex17, ms_xr2)
        ms_xr4 == Microstep_xr4(ms_ex16, ms_xr3)
        ms_xr5 == Microstep_xr5(ms_ex15, ms_xr4)
        ms_xr6 == Microstep_xr6(ms_ex14, ms_xr5)
        ms_xr7 == Microstep_xr7(ms_ex13, ms_xr6)
        ms_xr8 == Microstep_xr8(ms_ex12, ms_xr7)
        ms_xr9 == Microstep_xr9(ms_ex11, ms_xr8)
        ms_xr10 == Microstep_xr10(ms_ex10, ms_xr9)
        ms_xr11 == Microstep_xr11(ms_ex9, ms_xr10)
        ms_xr12 == Microstep_xr12(ms_ex8, ms_xr11)
        ms_xr13 == Microstep_xr13(ms_ex7, ms_xr12)
        ms_xr14 == Microstep_xr14(ms_ex6, ms_xr13)
        ms_xr15 == Microstep_xr15(ms_ex5, ms_xr14)
        ms_xr16 == Microstep_xr16(ms_ex4, ms_xr15)
        ms_xr17 == Microstep_xr17(ms_ex3, ms_xr16)
        ms_xr18 == Microstep_xr18(ms_ex2, ms_xr17)
        ms_xr19 == Microstep_xr19(ms_ex1, ms_xr18)
        ms_xr20 == Microstep_xr20(ms_ex0, ms_xr19)
        ms_xo1 == Microstep_xo1(m, ms_ex0)
        ms_xo2 == Microstep_xo2(ms_ex1, ms_xo1)
        ms_xo3 == Microstep_xo3(ms_ex2, ms_xo2)
        ms_xo4 == Microstep_xo4(ms_ex3, ms_xo3)
        ms_xo5 == Microstep_xo5(ms_ex4, ms_xo4)
        ms_xo6 == Microstep_xo6(ms_ex5, ms_xo5)
        ms_xo7 == Microstep_xo7(ms_ex6, ms_xo6)
        ms_xo8 == Microstep_xo8(ms_ex7, ms_xo7)
        ms_xo9 == Microstep_xo9(ms_ex8, ms_xo8)
        ms_xo10 == Microstep_xo10(ms_ex9, ms_xo9)
        ms_xo11 == Microstep_xo11(ms_ex10, ms_xo10)
        ms_xo12 == Microstep_xo12(ms_ex11, ms_xo11)
        ms_xo13 == Microstep_xo13(ms_ex12, ms_xo12)
        ms_xo14 == Microstep_xo14(ms_ex13, ms_xo13)
        ms_xo15 == Microstep_xo15(ms_ex14, ms_xo14)
        ms_xo16 == Microstep_xo16(ms_ex15, ms_xo15)
        ms_xo17 == Microstep_xo17(ms_ex16, ms_xo16)
        ms_xo18 == Microstep_xo18(ms_ex17, ms_xo17)
        ms_xo19 == Microstep_xo19(ms_ex18, ms_xo18)
        ms_xo20 == Microstep_xo20(ms_ex19, ms_xo19)
        ms_exited == IF ExitOrder THEN ms_xr20 ELSE ms_xo20
        ms_left == Microstep_left(ms_ex0, ms_ex1, ms_ex2, ms_ex3, ms_ex4, ms_ex5, ms_ex6, ms_ex7, ms_ex8, ms_ex9, ms_ex10, ms_ex11, ms_ex12, ms_ex13, ms_ex14, ms_ex15, ms_ex16, ms_ex17, ms_ex18, ms_ex19, ms_exited)
        \* @type: Seq(Str);
        ms_exitSeq == IF ExitOrder THEN (IF ms_ex19 THEN <<"Closed">> ELSE <<>>) \o (IF ms_ex18 THEN <<"MemberExpired">> ELSE <<>>) \o (IF ms_ex17 THEN <<"MemberActive">> ELSE <<>>) \o (IF ms_ex16 THEN <<"GroupStopped">> ELSE <<>>) \o (IF ms_ex15 THEN <<"GroupRunning">> ELSE <<>>) \o (IF ms_ex14 THEN <<"GroupOpening">> ELSE <<>>) \o (IF ms_ex13 THEN <<"Held">> ELSE <<>>) \o (IF ms_ex12 THEN <<"Backoff">> ELSE <<>>) \o (IF ms_ex11 THEN <<"Departing">> ELSE <<>>) \o (IF ms_ex10 THEN <<"Released">> ELSE <<>>) \o (IF ms_ex9 THEN <<"Closing">> ELSE <<>>) \o (IF ms_ex8 THEN <<"Established">> ELSE <<>>) \o (IF ms_ex7 THEN <<"SentInitAck">> ELSE <<>>) \o (IF ms_ex6 THEN <<"AwaitingInitSyn">> ELSE <<>>) \o (IF ms_ex5 THEN <<"Accepting">> ELSE <<>>) \o (IF ms_ex4 THEN <<"GotInitAck">> ELSE <<>>) \o (IF ms_ex3 THEN <<"SentInitSyn">> ELSE <<>>) \o (IF ms_ex2 THEN <<"Opening">> ELSE <<>>) \o (IF ms_ex1 THEN <<"Dialing">> ELSE <<>>) \o (IF ms_ex0 THEN <<"Idle">> ELSE <<>>) ELSE (IF ms_ex0 THEN <<"Idle">> ELSE <<>>) \o (IF ms_ex1 THEN <<"Dialing">> ELSE <<>>) \o (IF ms_ex2 THEN <<"Opening">> ELSE <<>>) \o (IF ms_ex3 THEN <<"SentInitSyn">> ELSE <<>>) \o (IF ms_ex4 THEN <<"GotInitAck">> ELSE <<>>) \o (IF ms_ex5 THEN <<"Accepting">> ELSE <<>>) \o (IF ms_ex6 THEN <<"AwaitingInitSyn">> ELSE <<>>) \o (IF ms_ex7 THEN <<"SentInitAck">> ELSE <<>>) \o (IF ms_ex8 THEN <<"Established">> ELSE <<>>) \o (IF ms_ex9 THEN <<"Closing">> ELSE <<>>) \o (IF ms_ex10 THEN <<"Released">> ELSE <<>>) \o (IF ms_ex11 THEN <<"Departing">> ELSE <<>>) \o (IF ms_ex12 THEN <<"Backoff">> ELSE <<>>) \o (IF ms_ex13 THEN <<"Held">> ELSE <<>>) \o (IF ms_ex14 THEN <<"GroupOpening">> ELSE <<>>) \o (IF ms_ex15 THEN <<"GroupRunning">> ELSE <<>>) \o (IF ms_ex16 THEN <<"GroupStopped">> ELSE <<>>) \o (IF ms_ex17 THEN <<"MemberActive">> ELSE <<>>) \o (IF ms_ex18 THEN <<"MemberExpired">> ELSE <<>>) \o (IF ms_ex19 THEN <<"Closed">> ELSE <<>>)
        ms_c1 == Microstep_c1(sel, ms_left)
        ms_c2 == Microstep_c2(sel, ms_c1)
        ms_c3 == Microstep_c3(sel, ms_c2)
        ms_c4 == Microstep_c4(sel, ms_c3)
        ms_c5 == Microstep_c5(sel, ms_c4)
        ms_c6 == Microstep_c6(sel, ms_c5)
        ms_c7 == Microstep_c7(sel, ms_c6)
        ms_c9 == Microstep_c9(sel, ms_c7)
        ms_c14 == Microstep_c14(sel, ms_c9)
        ms_c16 == Microstep_c16(sel, ms_c14)
        ms_fired == ms_c16
        ms_fr1 == ((sel.pick[1] = 1) \/ (sel.pick[2] = 9) \/ (sel.pick[9] = 55) \/ (sel.pick[10] = 60) \/ (sel.pick[11] = 62) \/ (sel.pick[12] = 64))
        ms_fp2 == ((sel.pick[3] = 21) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Opening)
        ms_fp5 == ((sel.pick[5] = 31) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Accepting)
        ms_fr8 == ((sel.pick[4] = 23) \/ (sel.pick[6] = 32))
        ms_fr9 == ((sel.pick[3] = 14) \/ (sel.pick[3] = 15) \/ (sel.pick[3] = 16) \/ (sel.pick[3] = 22) \/ (sel.pick[4] = 14) \/ (sel.pick[4] = 15) \/ (sel.pick[4] = 16) \/ (sel.pick[4] = 24) \/ (sel.pick[5] = 26) \/ (sel.pick[5] = 27) \/ (sel.pick[6] = 26) \/ (sel.pick[6] = 27) \/ (sel.pick[6] = 33) \/ (sel.pick[6] = 34) \/ (sel.pick[6] = 35) \/ (sel.pick[6] = 36) \/ (sel.pick[7] = 38) \/ (sel.pick[7] = 43) \/ (sel.pick[7] = 44) \/ (sel.pick[7] = 47) \/ (sel.pick[7] = 52))
        ms_fr10 == ((sel.pick[3] = 18) \/ (sel.pick[3] = 19) \/ (sel.pick[4] = 18) \/ (sel.pick[4] = 19) \/ (sel.pick[5] = 25) \/ (sel.pick[5] = 28) \/ (sel.pick[5] = 29) \/ (sel.pick[6] = 25) \/ (sel.pick[6] = 28) \/ (sel.pick[6] = 29) \/ (sel.pick[7] = 40) \/ (sel.pick[7] = 45) \/ (sel.pick[7] = 46) \/ (sel.pick[7] = 49) \/ (sel.pick[7] = 51) \/ (sel.pick[8] = 53) \/ (sel.pick[8] = 54))
        ms_fr11 == ((sel.pick[7] = 39) \/ (sel.pick[7] = 48) \/ (sel.pick[7] = 50))
        ms_fr12 == ((sel.pick[2] = 10) \/ (sel.pick[9] = 56))
        ms_fr13 == ((sel.pick[3] = 17) \/ (sel.pick[4] = 17))
        ms_fr16 == ((sel.pick[13] = 67) \/ (sel.pick[14] = 69) \/ (sel.pick[14] = 70))
        ms_fr17 == ((sel.pick[1] = 4) \/ (sel.pick[16] = 74))
        ms_fr18 == ((sel.pick[16] = 73) \/ (sel.pick[16] = 75))
        ms_fr19 == ((sel.pick[1] = 5) \/ (sel.pick[1] = 6) \/ (sel.pick[2] = 11) \/ (sel.pick[2] = 12) \/ (sel.pick[2] = 13) \/ (sel.pick[3] = 20) \/ (sel.pick[4] = 20) \/ (sel.pick[5] = 30) \/ (sel.pick[6] = 30) \/ (sel.pick[9] = 57) \/ (sel.pick[9] = 58) \/ (sel.pick[9] = 59) \/ (sel.pick[10] = 61) \/ (sel.pick[11] = 63) \/ (sel.pick[12] = 65) \/ (sel.pick[15] = 71))
        ms_in2 == ((sel.pick[2] = 7) \/ ms_fp2)
        ms_in5 == ((sel.pick[1] = 2) \/ ms_fp5)
        ms_nd1 == Microstep_nd1(sel, ms_fired)
        ms_nd2 == Microstep_nd2(ms_fr1, ms_nd1)
        ms_nd3 == Microstep_nd3(ms_in2, ms_nd2)
        ms_nd4 == Microstep_nd4(sel, ms_nd3)
        ms_nd5 == Microstep_nd5(sel, ms_nd4)
        ms_nd6 == Microstep_nd6(ms_in5, ms_nd5)
        ms_nd7 == Microstep_nd7(sel, ms_nd6)
        ms_nd8 == Microstep_nd8(sel, ms_nd7)
        ms_nd9 == Microstep_nd9(ms_fr8, ms_nd8)
        ms_nd10 == Microstep_nd10(ms_fr9, ms_nd9)
        ms_nd11 == Microstep_nd11(ms_fr10, ms_nd10)
        ms_nd12 == Microstep_nd12(ms_fr11, ms_nd11)
        ms_nd13 == Microstep_nd13(ms_fr12, ms_nd12)
        ms_nd14 == Microstep_nd14(ms_fr13, ms_nd13)
        ms_nd15 == Microstep_nd15(sel, ms_nd14)
        ms_nd16 == Microstep_nd16(sel, ms_nd15)
        ms_nd17 == Microstep_nd17(ms_fr16, ms_nd16)
        ms_nd18 == Microstep_nd18(ms_fr17, ms_nd17)
        ms_nd19 == Microstep_nd19(ms_fr18, ms_nd18)
        ms_nd20 == Microstep_nd20(ms_fr19, ms_nd19)
        ms_nr1 == Microstep_nr1(ms_fired, ms_fr19)
        ms_nr2 == Microstep_nr2(ms_fr18, ms_nr1)
        ms_nr3 == Microstep_nr3(ms_fr17, ms_nr2)
        ms_nr4 == Microstep_nr4(ms_fr16, ms_nr3)
        ms_nr5 == Microstep_nr5(sel, ms_nr4)
        ms_nr6 == Microstep_nr6(sel, ms_nr5)
        ms_nr7 == Microstep_nr7(ms_fr13, ms_nr6)
        ms_nr8 == Microstep_nr8(ms_fr12, ms_nr7)
        ms_nr9 == Microstep_nr9(ms_fr11, ms_nr8)
        ms_nr10 == Microstep_nr10(ms_fr10, ms_nr9)
        ms_nr11 == Microstep_nr11(ms_fr9, ms_nr10)
        ms_nr12 == Microstep_nr12(ms_fr8, ms_nr11)
        ms_nr13 == Microstep_nr13(sel, ms_nr12)
        ms_nr14 == Microstep_nr14(sel, ms_nr13)
        ms_nr15 == Microstep_nr15(ms_in5, ms_nr14)
        ms_nr16 == Microstep_nr16(sel, ms_nr15)
        ms_nr17 == Microstep_nr17(sel, ms_nr16)
        ms_nr18 == Microstep_nr18(ms_in2, ms_nr17)
        ms_nr19 == Microstep_nr19(ms_fr1, ms_nr18)
        ms_nr20 == Microstep_nr20(sel, ms_nr19)
        ms_entered == IF EntryOrder THEN ms_nd20 ELSE ms_nr20
        \* @type: Seq(Str);
        ms_entrySeq == IF EntryOrder THEN (IF (sel.pick[17] = 76) THEN <<"Idle">> ELSE <<>>) \o (IF ms_fr1 THEN <<"Dialing">> ELSE <<>>) \o (IF ms_in2 THEN <<"Opening">> ELSE <<>>) \o (IF (sel.pick[2] = 7) THEN <<"SentInitSyn">> ELSE <<>>) \o (IF (sel.pick[3] = 21) THEN <<"GotInitAck">> ELSE <<>>) \o (IF ms_in5 THEN <<"Accepting">> ELSE <<>>) \o (IF (sel.pick[1] = 2) THEN <<"AwaitingInitSyn">> ELSE <<>>) \o (IF (sel.pick[5] = 31) THEN <<"SentInitAck">> ELSE <<>>) \o (IF ms_fr8 THEN <<"Established">> ELSE <<>>) \o (IF ms_fr9 THEN <<"Closing">> ELSE <<>>) \o (IF ms_fr10 THEN <<"Released">> ELSE <<>>) \o (IF ms_fr11 THEN <<"Departing">> ELSE <<>>) \o (IF ms_fr12 THEN <<"Backoff">> ELSE <<>>) \o (IF ms_fr13 THEN <<"Held">> ELSE <<>>) \o (IF (sel.pick[1] = 3) THEN <<"GroupOpening">> ELSE <<>>) \o (IF (sel.pick[13] = 66) THEN <<"GroupRunning">> ELSE <<>>) \o (IF ms_fr16 THEN <<"GroupStopped">> ELSE <<>>) \o (IF ms_fr17 THEN <<"MemberActive">> ELSE <<>>) \o (IF ms_fr18 THEN <<"MemberExpired">> ELSE <<>>) \o (IF ms_fr19 THEN <<"Closed">> ELSE <<>>) ELSE (IF ms_fr19 THEN <<"Closed">> ELSE <<>>) \o (IF ms_fr18 THEN <<"MemberExpired">> ELSE <<>>) \o (IF ms_fr17 THEN <<"MemberActive">> ELSE <<>>) \o (IF ms_fr16 THEN <<"GroupStopped">> ELSE <<>>) \o (IF (sel.pick[13] = 66) THEN <<"GroupRunning">> ELSE <<>>) \o (IF (sel.pick[1] = 3) THEN <<"GroupOpening">> ELSE <<>>) \o (IF ms_fr13 THEN <<"Held">> ELSE <<>>) \o (IF ms_fr12 THEN <<"Backoff">> ELSE <<>>) \o (IF ms_fr11 THEN <<"Departing">> ELSE <<>>) \o (IF ms_fr10 THEN <<"Released">> ELSE <<>>) \o (IF ms_fr9 THEN <<"Closing">> ELSE <<>>) \o (IF ms_fr8 THEN <<"Established">> ELSE <<>>) \o (IF (sel.pick[5] = 31) THEN <<"SentInitAck">> ELSE <<>>) \o (IF (sel.pick[1] = 2) THEN <<"AwaitingInitSyn">> ELSE <<>>) \o (IF ms_in5 THEN <<"Accepting">> ELSE <<>>) \o (IF (sel.pick[3] = 21) THEN <<"GotInitAck">> ELSE <<>>) \o (IF (sel.pick[2] = 7) THEN <<"SentInitSyn">> ELSE <<>>) \o (IF ms_in2 THEN <<"Opening">> ELSE <<>>) \o (IF ms_fr1 THEN <<"Dialing">> ELSE <<>>) \o (IF (sel.pick[17] = 76) THEN <<"Idle">> ELSE <<>>)
    IN  [m |-> ms_entered,
        told |-> [exited |-> ms_exitSeq, fired |-> Fired(sel), entered |-> ms_entrySeq,
                  called |-> ms_entered.calls]]

\* The calls of the document that wait, the most completions held at once.
\* @type: Int;
WaitingCalls == 0

\* AppendixD.tla's NotCancelled: no call of the document waits, so none is
\* held.
\* @type: (Seq($fawaited), Seq(Str)) => Seq($fawaited);
NotCancelled(nc_aw, nc_exited) == nc_aw

\* AppendixD.tla's TakeEvent.
\* @type: $fmachine => $fresult;
TakeEvent(m) ==
    LET tk_sel == SelectTransitions(m.event, m)
        tk_raised == [m EXCEPT !.intq = QueueCat(@, tk_sel.raise), !.cut = @ \/ tk_sel.cut]
    IN  IF Fires(tk_sel) THEN Microstep(tk_sel, tk_raised)
        ELSE [m |-> tk_raised, told |-> NoTold]

\* AppendixD.tla's NextInMacrostep. Its two branches, a microstep on the
\* eventless selection and TakeEvent of the event taken off the internal
\* queue, each end in a microstep; the selection that fires and the machine
\* it runs on are chosen first, so the microstep is written once and a
\* symbolic run expands it once (docs/adr/0156, D17, decision 7).
\* @type: $fmachine => $fresult;
NextInMacrostep(m) ==
    LET nm_sel == SelectEventlessTransitions(m)
        nm_raised == [m EXCEPT !.intq = QueueCat(@, nm_sel.raise), !.cut = @ \/ nm_sel.cut]
        nm_eventless == Fires(nm_sel)
        nm_taken == [nm_raised EXCEPT !.intq = QueueTail(@), !.event = nm_raised.intq.s1]
        nm_evsel == SelectTransitions(nm_taken.event, nm_taken)
        nm_in == IF nm_eventless THEN nm_raised
                 ELSE [nm_taken EXCEPT !.intq = QueueCat(@, nm_evsel.raise),
                                       !.cut = @ \/ nm_evsel.cut]
        nm_fsel == IF nm_eventless THEN nm_sel ELSE nm_evsel
    IN  IF ~nm_eventless /\ nm_raised.intq.len = 0 THEN [m |-> nm_raised, told |-> NoTold]
        ELSE IF Fires(nm_fsel) THEN Microstep(nm_fsel, nm_in)
        ELSE [m |-> nm_in, told |-> NoTold]

\* AppendixD.tla's MacrostepDone.
\* @type: $fmachine => Bool;
MacrostepDone(m) ==
    LET md_sel == SelectEventlessTransitions(m)
    IN  ~Fires(md_sel) /\ m.intq.len + Len(md_sel.raise) = 0

\* AppendixD.tla's Settled.
\* @type: Bool;
Settled == phase = "loop" /\ MacrostepDone(Machine) /\ invoking = {} /\ externalQueue.len = 0

\* AppendixD.tla's TurnOpened.
\* @type: Set($data);
TurnOpened == IF Settled THEN DocSample(FALSE, datamodel) ELSE {datamodel}

\* @type: $fresult => Bool;
Becomes(r) ==
    /\ active' = r.m.conf
    /\ recorded' = r.m.hist
    /\ datamodel' = r.m.data
    /\ internalQueue' = r.m.intq
    /\ externalQueue' = r.m.extq
    /\ delayed' = r.m.delayed
    /\ currentEvent' = r.m.event
    /\ phase' = r.m.phase
    /\ told' = r.told
    /\ invoking' = r.m.inv
    /\ services' = services
    /\ awaited' = NotCancelled(awaited, r.told.exited)

\* AppendixD.tla's Init.
\* @type: Bool;
Init ==
    /\ active = Unstarted.conf
    /\ recorded = Unstarted.hist
    /\ datamodel \in DocSample(TRUE, Unstarted.data)
    /\ internalQueue = Unstarted.intq
    /\ externalQueue = Unstarted.extq
    /\ delayed = Unstarted.delayed
    /\ currentEvent = Unstarted.event
    /\ phase = Unstarted.phase
    /\ told = NoTold
    /\ arrived = 0
    /\ outcome = None
    /\ invoking = Unstarted.inv
    /\ services \in DocServicesStart
    /\ awaited = <<>>

\* The stage st_nd1 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nd1(st_bound) ==
    LET st_nd1a == [st_bound EXCEPT !.conf.s_Idle = TRUE]
    IN  st_nd1a

\* The stage st_nr20 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nr20(st_bound) ==
    LET st_nr20a == [st_bound EXCEPT !.conf.s_Idle = TRUE]
    IN  st_nr20a

\* AppendixD.tla's StartFrom.
\* @type: $fmachine => $fresult;
StartFrom(m) ==
    LET st_b == [m EXCEPT !.phase = "loop"]
        st_bound == RunBlock("datamodel", st_b)
        st_nd1 == StartFrom_nd1(st_bound)
        st_nr20 == StartFrom_nr20(st_bound)
        st_entered == IF EntryOrder THEN st_nd1 ELSE st_nr20
        \* @type: Seq(Str);
        st_entrySeq == <<"Idle">>
    IN  [m |-> st_entered,
        told |-> [NoTold EXCEPT !.fired = <<79>>, !.entered = st_entrySeq,
                                !.called = st_entered.calls]]

\* @type: Bool;
CanStart == phase = "start"
\* @type: $fresult;
StartResult == StartFrom(Machine)

\* @type: $fselection;
EventlessSelection == SelectEventlessTransitions(Machine)

\* @type: Bool;
CanEventless == phase = "loop" /\ Fires(EventlessSelection)
\* @type: $fresult;
EventlessResult == NextInMacrostep(Machine)

\* @type: Bool;
CanInternal ==
    /\ phase = "loop"
    /\ ~Fires(EventlessSelection)
    /\ internalQueue.len + Len(EventlessSelection.raise) # 0
\* @type: $fresult;
InternalResult == NextInMacrostep(Machine)

\* @type: Bool;
CanExternal ==
    /\ phase = "loop"
    /\ externalQueue.len # 0
    /\ RunToCompletion => (MacrostepDone(Machine) /\ invoking = {})
\* @type: $fresult;
ExternalResult == TakeEvent([Machine EXCEPT !.extq = QueueTail(@), !.event = externalQueue.s1])

\* @type: Bool;
CanStop == phase = "exit"

\* The stage sp_xr1 of StopResult.
\* @type: $fmachine;
StopResult_xr1 ==
    IF active.s_Closed THEN [Machine EXCEPT !.conf.s_Closed = IF ExitOneByOne THEN FALSE ELSE @] ELSE Machine

\* The stage sp_xr2 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr2(sp_xr1) ==
    IF active.s_MemberExpired THEN [sp_xr1 EXCEPT !.conf.s_MemberExpired = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr1

\* The stage sp_xr3 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr3(sp_xr2) ==
    IF active.s_MemberActive THEN [RunBlock("onexit MemberActive", sp_xr2) EXCEPT !.conf.s_MemberActive = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr2

\* The stage sp_xr4 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr4(sp_xr3) ==
    IF active.s_GroupStopped THEN [sp_xr3 EXCEPT !.conf.s_GroupStopped = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr3

\* The stage sp_xr5 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr5(sp_xr4) ==
    IF active.s_GroupRunning THEN [RunBlock("onexit GroupRunning", sp_xr4) EXCEPT !.conf.s_GroupRunning = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr4

\* The stage sp_xr6 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr6(sp_xr5) ==
    IF active.s_GroupOpening THEN [sp_xr5 EXCEPT !.conf.s_GroupOpening = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr5

\* The stage sp_xr7 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr7(sp_xr6) ==
    IF active.s_Held THEN [sp_xr6 EXCEPT !.conf.s_Held = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr6

\* The stage sp_xr8 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr8(sp_xr7) ==
    IF active.s_Backoff THEN [RunBlock("onexit Backoff", sp_xr7) EXCEPT !.conf.s_Backoff = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr7

\* The stage sp_xr9 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr9(sp_xr8) ==
    IF active.s_Departing THEN [sp_xr8 EXCEPT !.conf.s_Departing = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr8

\* The stage sp_xr10 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr10(sp_xr9) ==
    IF active.s_Released THEN [sp_xr9 EXCEPT !.conf.s_Released = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr9

\* The stage sp_xr11 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr11(sp_xr10) ==
    IF active.s_Closing THEN [RunBlock("onexit Closing", sp_xr10) EXCEPT !.conf.s_Closing = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr10

\* The stage sp_xr12 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr12(sp_xr11) ==
    IF active.s_Established THEN [RunBlock("onexit Established", sp_xr11) EXCEPT !.conf.s_Established = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr11

\* The stage sp_xr13 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr13(sp_xr12) ==
    IF active.s_SentInitAck THEN [RunBlock("onexit SentInitAck", sp_xr12) EXCEPT !.conf.s_SentInitAck = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr12

\* The stage sp_xr14 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr14(sp_xr13) ==
    IF active.s_AwaitingInitSyn THEN [RunBlock("onexit AwaitingInitSyn", sp_xr13) EXCEPT !.conf.s_AwaitingInitSyn = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr13

\* The stage sp_xr15 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr15(sp_xr14) ==
    IF active.s_Accepting THEN [RunBlock("onexit Accepting", sp_xr14) EXCEPT !.conf.s_Accepting = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr14

\* The stage sp_xr16 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr16(sp_xr15) ==
    IF active.s_GotInitAck THEN [RunBlock("onexit GotInitAck", sp_xr15) EXCEPT !.conf.s_GotInitAck = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr15

\* The stage sp_xr17 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr17(sp_xr16) ==
    IF active.s_SentInitSyn THEN [RunBlock("onexit SentInitSyn", sp_xr16) EXCEPT !.conf.s_SentInitSyn = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr16

\* The stage sp_xr18 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr18(sp_xr17) ==
    IF active.s_Opening THEN [RunBlock("onexit Opening", sp_xr17) EXCEPT !.conf.s_Opening = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr17

\* The stage sp_xr19 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr19(sp_xr18) ==
    IF active.s_Dialing THEN [RunBlock("onexit Dialing", sp_xr18) EXCEPT !.conf.s_Dialing = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr18

\* The stage sp_xr20 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr20(sp_xr19) ==
    IF active.s_Idle THEN [sp_xr19 EXCEPT !.conf.s_Idle = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr19

\* The stage sp_xo1 of StopResult.
\* @type: $fmachine;
StopResult_xo1 ==
    IF active.s_Idle THEN [Machine EXCEPT !.conf.s_Idle = IF ExitOneByOne THEN FALSE ELSE @] ELSE Machine

\* The stage sp_xo2 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo2(sp_xo1) ==
    IF active.s_Dialing THEN [RunBlock("onexit Dialing", sp_xo1) EXCEPT !.conf.s_Dialing = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo1

\* The stage sp_xo3 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo3(sp_xo2) ==
    IF active.s_Opening THEN [RunBlock("onexit Opening", sp_xo2) EXCEPT !.conf.s_Opening = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo2

\* The stage sp_xo4 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo4(sp_xo3) ==
    IF active.s_SentInitSyn THEN [RunBlock("onexit SentInitSyn", sp_xo3) EXCEPT !.conf.s_SentInitSyn = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo3

\* The stage sp_xo5 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo5(sp_xo4) ==
    IF active.s_GotInitAck THEN [RunBlock("onexit GotInitAck", sp_xo4) EXCEPT !.conf.s_GotInitAck = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo4

\* The stage sp_xo6 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo6(sp_xo5) ==
    IF active.s_Accepting THEN [RunBlock("onexit Accepting", sp_xo5) EXCEPT !.conf.s_Accepting = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo5

\* The stage sp_xo7 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo7(sp_xo6) ==
    IF active.s_AwaitingInitSyn THEN [RunBlock("onexit AwaitingInitSyn", sp_xo6) EXCEPT !.conf.s_AwaitingInitSyn = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo6

\* The stage sp_xo8 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo8(sp_xo7) ==
    IF active.s_SentInitAck THEN [RunBlock("onexit SentInitAck", sp_xo7) EXCEPT !.conf.s_SentInitAck = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo7

\* The stage sp_xo9 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo9(sp_xo8) ==
    IF active.s_Established THEN [RunBlock("onexit Established", sp_xo8) EXCEPT !.conf.s_Established = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo8

\* The stage sp_xo10 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo10(sp_xo9) ==
    IF active.s_Closing THEN [RunBlock("onexit Closing", sp_xo9) EXCEPT !.conf.s_Closing = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo9

\* The stage sp_xo11 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo11(sp_xo10) ==
    IF active.s_Released THEN [sp_xo10 EXCEPT !.conf.s_Released = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo10

\* The stage sp_xo12 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo12(sp_xo11) ==
    IF active.s_Departing THEN [sp_xo11 EXCEPT !.conf.s_Departing = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo11

\* The stage sp_xo13 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo13(sp_xo12) ==
    IF active.s_Backoff THEN [RunBlock("onexit Backoff", sp_xo12) EXCEPT !.conf.s_Backoff = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo12

\* The stage sp_xo14 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo14(sp_xo13) ==
    IF active.s_Held THEN [sp_xo13 EXCEPT !.conf.s_Held = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo13

\* The stage sp_xo15 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo15(sp_xo14) ==
    IF active.s_GroupOpening THEN [sp_xo14 EXCEPT !.conf.s_GroupOpening = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo14

\* The stage sp_xo16 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo16(sp_xo15) ==
    IF active.s_GroupRunning THEN [RunBlock("onexit GroupRunning", sp_xo15) EXCEPT !.conf.s_GroupRunning = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo15

\* The stage sp_xo17 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo17(sp_xo16) ==
    IF active.s_GroupStopped THEN [sp_xo16 EXCEPT !.conf.s_GroupStopped = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo16

\* The stage sp_xo18 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo18(sp_xo17) ==
    IF active.s_MemberActive THEN [RunBlock("onexit MemberActive", sp_xo17) EXCEPT !.conf.s_MemberActive = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo17

\* The stage sp_xo19 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo19(sp_xo18) ==
    IF active.s_MemberExpired THEN [sp_xo18 EXCEPT !.conf.s_MemberExpired = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo18

\* The stage sp_xo20 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo20(sp_xo19) ==
    IF active.s_Closed THEN [sp_xo19 EXCEPT !.conf.s_Closed = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo19

\* AppendixD.tla's StopResult.
\* @type: $fresult;
StopResult ==
    LET sp_xr1 == StopResult_xr1
        sp_xr2 == StopResult_xr2(sp_xr1)
        sp_xr3 == StopResult_xr3(sp_xr2)
        sp_xr4 == StopResult_xr4(sp_xr3)
        sp_xr5 == StopResult_xr5(sp_xr4)
        sp_xr6 == StopResult_xr6(sp_xr5)
        sp_xr7 == StopResult_xr7(sp_xr6)
        sp_xr8 == StopResult_xr8(sp_xr7)
        sp_xr9 == StopResult_xr9(sp_xr8)
        sp_xr10 == StopResult_xr10(sp_xr9)
        sp_xr11 == StopResult_xr11(sp_xr10)
        sp_xr12 == StopResult_xr12(sp_xr11)
        sp_xr13 == StopResult_xr13(sp_xr12)
        sp_xr14 == StopResult_xr14(sp_xr13)
        sp_xr15 == StopResult_xr15(sp_xr14)
        sp_xr16 == StopResult_xr16(sp_xr15)
        sp_xr17 == StopResult_xr17(sp_xr16)
        sp_xr18 == StopResult_xr18(sp_xr17)
        sp_xr19 == StopResult_xr19(sp_xr18)
        sp_xr20 == StopResult_xr20(sp_xr19)
        sp_xo1 == StopResult_xo1
        sp_xo2 == StopResult_xo2(sp_xo1)
        sp_xo3 == StopResult_xo3(sp_xo2)
        sp_xo4 == StopResult_xo4(sp_xo3)
        sp_xo5 == StopResult_xo5(sp_xo4)
        sp_xo6 == StopResult_xo6(sp_xo5)
        sp_xo7 == StopResult_xo7(sp_xo6)
        sp_xo8 == StopResult_xo8(sp_xo7)
        sp_xo9 == StopResult_xo9(sp_xo8)
        sp_xo10 == StopResult_xo10(sp_xo9)
        sp_xo11 == StopResult_xo11(sp_xo10)
        sp_xo12 == StopResult_xo12(sp_xo11)
        sp_xo13 == StopResult_xo13(sp_xo12)
        sp_xo14 == StopResult_xo14(sp_xo13)
        sp_xo15 == StopResult_xo15(sp_xo14)
        sp_xo16 == StopResult_xo16(sp_xo15)
        sp_xo17 == StopResult_xo17(sp_xo16)
        sp_xo18 == StopResult_xo18(sp_xo17)
        sp_xo19 == StopResult_xo19(sp_xo18)
        sp_xo20 == StopResult_xo20(sp_xo19)
        sp_stopped == IF ExitOrder THEN sp_xr20 ELSE sp_xo20
        \* @type: Seq(Str);
        sp_seq == IF ExitOrder THEN (IF active.s_Closed THEN <<"Closed">> ELSE <<>>) \o (IF active.s_MemberExpired THEN <<"MemberExpired">> ELSE <<>>) \o (IF active.s_MemberActive THEN <<"MemberActive">> ELSE <<>>) \o (IF active.s_GroupStopped THEN <<"GroupStopped">> ELSE <<>>) \o (IF active.s_GroupRunning THEN <<"GroupRunning">> ELSE <<>>) \o (IF active.s_GroupOpening THEN <<"GroupOpening">> ELSE <<>>) \o (IF active.s_Held THEN <<"Held">> ELSE <<>>) \o (IF active.s_Backoff THEN <<"Backoff">> ELSE <<>>) \o (IF active.s_Departing THEN <<"Departing">> ELSE <<>>) \o (IF active.s_Released THEN <<"Released">> ELSE <<>>) \o (IF active.s_Closing THEN <<"Closing">> ELSE <<>>) \o (IF active.s_Established THEN <<"Established">> ELSE <<>>) \o (IF active.s_SentInitAck THEN <<"SentInitAck">> ELSE <<>>) \o (IF active.s_AwaitingInitSyn THEN <<"AwaitingInitSyn">> ELSE <<>>) \o (IF active.s_Accepting THEN <<"Accepting">> ELSE <<>>) \o (IF active.s_GotInitAck THEN <<"GotInitAck">> ELSE <<>>) \o (IF active.s_SentInitSyn THEN <<"SentInitSyn">> ELSE <<>>) \o (IF active.s_Opening THEN <<"Opening">> ELSE <<>>) \o (IF active.s_Dialing THEN <<"Dialing">> ELSE <<>>) \o (IF active.s_Idle THEN <<"Idle">> ELSE <<>>) ELSE (IF active.s_Idle THEN <<"Idle">> ELSE <<>>) \o (IF active.s_Dialing THEN <<"Dialing">> ELSE <<>>) \o (IF active.s_Opening THEN <<"Opening">> ELSE <<>>) \o (IF active.s_SentInitSyn THEN <<"SentInitSyn">> ELSE <<>>) \o (IF active.s_GotInitAck THEN <<"GotInitAck">> ELSE <<>>) \o (IF active.s_Accepting THEN <<"Accepting">> ELSE <<>>) \o (IF active.s_AwaitingInitSyn THEN <<"AwaitingInitSyn">> ELSE <<>>) \o (IF active.s_SentInitAck THEN <<"SentInitAck">> ELSE <<>>) \o (IF active.s_Established THEN <<"Established">> ELSE <<>>) \o (IF active.s_Closing THEN <<"Closing">> ELSE <<>>) \o (IF active.s_Released THEN <<"Released">> ELSE <<>>) \o (IF active.s_Departing THEN <<"Departing">> ELSE <<>>) \o (IF active.s_Backoff THEN <<"Backoff">> ELSE <<>>) \o (IF active.s_Held THEN <<"Held">> ELSE <<>>) \o (IF active.s_GroupOpening THEN <<"GroupOpening">> ELSE <<>>) \o (IF active.s_GroupRunning THEN <<"GroupRunning">> ELSE <<>>) \o (IF active.s_GroupStopped THEN <<"GroupStopped">> ELSE <<>>) \o (IF active.s_MemberActive THEN <<"MemberActive">> ELSE <<>>) \o (IF active.s_MemberExpired THEN <<"MemberExpired">> ELSE <<>>) \o (IF active.s_Closed THEN <<"Closed">> ELSE <<>>)
    IN  [m |-> [sp_stopped EXCEPT !.conf = Inactive, !.phase = "end", !.inv = {}],
        told |-> [NoTold EXCEPT !.exited = sp_seq, !.called = sp_stopped.calls]]

\* AppendixD.tla's StopOutcome: the first top-level final state active.
\* @type: Str;
StopOutcome == IF active.s_Closed THEN "Closed" ELSE None

\* AppendixD.tla's CanInvoke.
\* @type: Bool;
CanInvoke == phase = "loop" /\ invoking # {} /\ MacrostepDone(Machine)

\* AppendixD.tla's InvokeAnswers.
\* @type: Set($fanswer);
InvokeAnswers ==
    {NoAnswer(services)}

\* A computation of the calls is Beyond.
\* @type: Bool;
InvokeCut == \E a \in InvokeAnswers : a.cut

\* AppendixD.tla's Handed.
\* @type: $event => Bool;
Handed(e) ==
    VariantTag(e) \in DOMAIN DocTakers => DocTakers[VariantTag(e)] \cap configuration # {}

\* AppendixD.tla's CutHere.
\* @type: Bool;
CutHere ==
    \/ CanStart /\ StartResult.m.cut
    \/ phase = "loop" /\ EventlessSelection.cut
    \/ CanEventless /\ EventlessResult.m.cut
    \/ CanInternal /\ InternalResult.m.cut
    \/ CanExternal /\ ExternalResult.m.cut
    \/ CanStop /\ StopResult.m.cut
    \/ CanInvoke /\ InvokeCut

\* The cut a step of the loop can reach. The start, the loop and the exit
\* are distinct phases, so CutHere under a step's guard is its own phase's
\* part; the loop's steps share all of the loop's, since an eventless step
\* and an external one are both enabled where RunToCompletion is taken out.
\* Each step carries only its phase's cut, so a symbolic run does not
\* expand the other phases' results in it (docs/adr/0156, D17, decision 7).
\* @type: Bool;
CutInLoop ==
    \/ EventlessSelection.cut
    \/ (CanEventless \/ CanInternal) /\ EventlessResult.m.cut
    \/ CanExternal /\ ExternalResult.m.cut
    \/ CanInvoke /\ InvokeCut

\* @type: Bool;
Start == CanStart /\ ~StartResult.m.cut /\ Becomes(StartResult) /\ UNCHANGED <<arrived, outcome>>

\* AppendixD.tla's Eventless and Internal, which the trace and properties
\* modules name; Step takes them as Macrostep.
\* @type: Bool;
Eventless == CanEventless /\ ~CutInLoop /\ Becomes(EventlessResult) /\ UNCHANGED <<arrived, outcome>>

\* @type: Bool;
Internal == CanInternal /\ ~CutInLoop /\ Becomes(InternalResult) /\ UNCHANGED <<arrived, outcome>>

\* Eventless \/ Internal: both results are NextInMacrostep(Machine), so the
\* step is written with it once.
\* @type: Bool;
Macrostep ==
    /\ CanEventless \/ CanInternal
    /\ ~CutInLoop
    /\ Becomes(EventlessResult)
    /\ UNCHANGED <<arrived, outcome>>

\* @type: Bool;
External == CanExternal /\ ~CutInLoop /\ Becomes(ExternalResult) /\ UNCHANGED <<arrived, outcome>>

\* @type: Bool;
Stop ==
    CanStop /\ ~StopResult.m.cut /\ Becomes(StopResult) /\ outcome' = StopOutcome /\ UNCHANGED arrived

\* AppendixD.tla's Call: the queues are records of slots.
\* @type: Bool;
Call ==
    /\ CanInvoke
    /\ ~CutInLoop
    /\ \E a \in InvokeAnswers :
           /\ internalQueue' = QueueCat(internalQueue, a.intq)
           /\ externalQueue' = QueueCat(externalQueue, a.extq)
           /\ awaited' = awaited \o a.wait
           /\ services' = a.services
    /\ invoking' = {}
    /\ told' = NoTold
    /\ UNCHANGED <<active, recorded, datamodel, delayed, currentEvent, phase, arrived,
                   outcome>>

\* AppendixD.tla's DueReady, of a place i the delayed sends hold: the
\* machine is running, settled where ArriveSettled holds, and, for a send to
\* the internal queue, between macrosteps, once the calls the macrostep left
\* to make are made.
\* @type: Int => Bool;
DueReady(i) ==
    /\ phase = "loop"
    /\ i <= delayed.len
    /\ ArriveSettled => Settled
    /\ DelayedAt(delayed, i).internal => (MacrostepDone(Machine) /\ invoking = {})

\* AppendixD.tla's Due, of a place i the delayed sends hold: its event onto
\* the internal queue where the send was made to it, onto the external queue
\* where it was made to the session itself, and one made out of the session
\* told as the output it is.
\* @type: Int => Bool;
Due(i) ==
    LET du_send == DelayedAt(delayed, i)
    IN  /\ DueReady(i)
        /\ internalQueue' = IF du_send.internal THEN QueueCat(internalQueue, <<du_send.event>>)
                            ELSE internalQueue
        /\ externalQueue' = IF du_send.internal \/ du_send.out # <<>> THEN externalQueue
                            ELSE QueueCat(externalQueue, <<du_send.event>>)
        /\ delayed' = DelayedRemove(delayed, i)
        /\ datamodel' \in IF du_send.out = <<>> THEN TurnOpened ELSE {datamodel}
        /\ told' = [NoTold EXCEPT !.called = du_send.out]
        /\ UNCHANGED <<active, recorded, currentEvent, phase, arrived, outcome, invoking,
                       services, awaited>>

\* AppendixD.tla's Arrive.
\* @type: $event => Bool;
Arrive(e) ==
    /\ phase = "loop"
    /\ Handed(e)
    /\ IF ArriveSettled THEN Settled ELSE arrived < MaxOutside
    /\ externalQueue' = QueueCat(externalQueue, <<e>>)
    /\ arrived' = IF ArriveSettled THEN arrived ELSE arrived + 1
    /\ datamodel' \in TurnOpened
    /\ told' = NoTold
    /\ UNCHANGED <<active, recorded, internalQueue, delayed,
                   currentEvent, phase, outcome, invoking, services, awaited>>

\* AppendixD.tla's CompleteReady.
\* @type: Bool;
CompleteReady == phase = "loop" /\ (ArriveSettled => Settled)

\* AppendixD.tla's Complete, of a place i the completions held hold.
\* @type: Int => Bool;
Complete(i) ==
    /\ CallsComplete
    /\ CompleteReady
    /\ i <= Len(awaited)
    /\ externalQueue' = QueueCat(externalQueue, awaited[i].events)
    /\ awaited' = SubSeq(awaited, 1, i - 1) \o SubSeq(awaited, i + 1, Len(awaited))
    /\ datamodel' \in TurnOpened
    /\ told' = NoTold
    /\ UNCHANGED <<active, recorded, internalQueue, delayed,
                   currentEvent, phase, arrived, outcome, invoking, services>>

\* AppendixD.tla's CanComplete.
\* @type: Bool;
CanComplete == CallsComplete /\ CompleteReady /\ awaited # <<>>

\* AppendixD.tla's Completes.
\* @type: Bool;
Completes == \E i \in 1..WaitingCalls : Complete(i)

\* The machine's own steps, which LiveSpec's fairness is of.
\* @type: Bool;
Step == Start \/ Macrostep \/ External \/ Stop

\* One disjunct a named action, Step's written out beside the environment's,
\* so each action is an obligation of its own: of an inductive invariant,
\* that the action keeps it (docs/adr/0156, D4).
\* @type: Bool;
Next ==
    \/ Start
    \/ Macrostep
    \/ External
    \/ Stop
    \/ Call
    \/ \E i \in 1..DelayedCapacity : Due(i)
    \/ \E e \in Outside : Arrive(e)
    \/ \E i \in 1..WaitingCalls : Complete(i)

\* @type: Bool;
Spec == Init /\ [][Next]_vars

\* AppendixD.tla's Moves.
\* @type: $fresult => Bool;
Moves(r) == Kept(r.m) # Machine \/ r.told # told

\* AppendixD.tla's StepEnabled.
\* @type: Bool;
StepEnabled ==
    \/ CanStart /\ Moves(StartResult)
    \/ CanEventless /\ Moves(EventlessResult)
    \/ CanInternal /\ Moves(InternalResult)
    \/ CanExternal /\ Moves(ExternalResult)
    \/ CanStop /\ (Moves(StopResult) \/ StopOutcome # outcome)

\* AppendixD.tla's LiveSpec.
\* @type: Bool;
LiveSpec ==
    /\ Spec
    /\ []<>(~StepEnabled) \/ []<><<Step>>_vars
    /\ []<>(~CanInvoke) \/ []<><<Call>>_vars
    /\ []<>(~CanComplete) \/ []<><<Completes>>_vars

\* AppendixD.tla's CallsKeepPreconditions.
\* @type: Bool;
CallsKeepPreconditions == CanInvoke => \A a \in InvokeAnswers : a.kept

\* AppendixD.tla's Unstarted holds no state, and its StopResult leaves none.
\* @type: Bool;
InactiveBeforeAndAfter == phase \in {"start", "end"} => active = Inactive

\* AppendixD.tla's LegalConfiguration, of the configuration active holds.
\* @type: Bool;
OneChildOfScxml ==
    (active.s_Idle \/ active.s_Dialing \/ active.s_Opening \/ active.s_SentInitSyn \/ active.s_GotInitAck \/ active.s_Accepting \/ active.s_AwaitingInitSyn \/ active.s_SentInitAck \/ active.s_Established \/ active.s_Closing \/ active.s_Released \/ active.s_Departing \/ active.s_Backoff \/ active.s_Held \/ active.s_GroupOpening \/ active.s_GroupRunning \/ active.s_GroupStopped \/ active.s_MemberActive \/ active.s_MemberExpired \/ active.s_Closed) => (IF active.s_Idle THEN 1 ELSE 0) + (IF active.s_Dialing THEN 1 ELSE 0) + (IF active.s_Opening THEN 1 ELSE 0) + (IF active.s_Accepting THEN 1 ELSE 0) + (IF active.s_Established THEN 1 ELSE 0) + (IF active.s_Closing THEN 1 ELSE 0) + (IF active.s_Released THEN 1 ELSE 0) + (IF active.s_Departing THEN 1 ELSE 0) + (IF active.s_Backoff THEN 1 ELSE 0) + (IF active.s_Held THEN 1 ELSE 0) + (IF active.s_GroupOpening THEN 1 ELSE 0) + (IF active.s_GroupRunning THEN 1 ELSE 0) + (IF active.s_GroupStopped THEN 1 ELSE 0) + (IF active.s_MemberActive THEN 1 ELSE 0) + (IF active.s_MemberExpired THEN 1 ELSE 0) + (IF active.s_Closed THEN 1 ELSE 0) = 1
\* @type: Bool;
OneChildOfCompound ==
    /\ active.s_Opening => (IF active.s_SentInitSyn THEN 1 ELSE 0) + (IF active.s_GotInitAck THEN 1 ELSE 0) = 1
    /\ active.s_Accepting => (IF active.s_AwaitingInitSyn THEN 1 ELSE 0) + (IF active.s_SentInitAck THEN 1 ELSE 0) = 1
\* @type: Bool;
EveryChildOfParallel == TRUE
\* @type: Bool;
AncestorsClosed ==
    /\ active.s_SentInitSyn => active.s_Opening
    /\ active.s_GotInitAck => active.s_Opening
    /\ active.s_AwaitingInitSyn => active.s_Accepting
    /\ active.s_SentInitAck => active.s_Accepting
\* No history is a state active holds.
\* @type: Bool;
NoPseudoState == TRUE

\* @type: Bool;
LegalConfiguration ==
    /\ OneChildOfScxml
    /\ OneChildOfCompound
    /\ EveryChildOfParallel
    /\ AncestorsClosed
    /\ NoPseudoState

\* AppendixD.tla's ChildrenExitFirst.
\* @type: Bool;
ChildrenExitFirst ==
    \A i, j \in DOMAIN told.exited :
        i < j => <<told.exited[j], told.exited[i]>> \notin DescendantPairs

\* AppendixD.tla's ParentsEnterFirst.
\* @type: Bool;
ParentsEnterFirst ==
    \A i, j \in DOMAIN told.entered :
        i < j => <<told.entered[i], told.entered[j]>> \notin DescendantPairs

\* AppendixD.tla's EnterOnlyInactive.
\* @type: Bool;
EnterOnlyInactive ==
    [][\A i \in DOMAIN told'.entered :
           told'.entered[i] \in configuration =>
               \E j \in DOMAIN told'.exited : told'.exited[j] = told'.entered[i]]_vars

\* The type invariant of the flat module (docs/adr/0156, D4): each variable
\* holds a value of its type, as the tables give the values of each, and
\* each bounded structure holds no more than its bound.
\* @type: Set($fconf);
FlatConfigurations == [s_Idle: BOOLEAN, s_Dialing: BOOLEAN, s_Opening: BOOLEAN,
                       s_SentInitSyn: BOOLEAN, s_GotInitAck: BOOLEAN,
                       s_Accepting: BOOLEAN, s_AwaitingInitSyn: BOOLEAN,
                       s_SentInitAck: BOOLEAN, s_Established: BOOLEAN,
                       s_Closing: BOOLEAN, s_Released: BOOLEAN,
                       s_Departing: BOOLEAN, s_Backoff: BOOLEAN,
                       s_Held: BOOLEAN, s_GroupOpening: BOOLEAN,
                       s_GroupRunning: BOOLEAN, s_GroupStopped: BOOLEAN,
                       s_MemberActive: BOOLEAN, s_MemberExpired: BOOLEAN,
                       s_Closed: BOOLEAN]

\* @type: Set($fhist);
FlatHistoryValues == [FlatHistories -> FlatConfigurations]

\* A send pending: an event of the document, the id it was made under or
\* none, its mark, and the output it tells when due, a call of the
\* document's, or none.
\* @type: $pending => Bool;
PendingTyped(p) ==
    /\ DocEventOK(p.event)
    /\ VariantTag(p.id) \in {"Absent", "Present"}
    /\ p.mark \in Nat
    /\ \A k \in DOMAIN p.out : DocCallOK(p.out[k])

\* A queue of events: the count it holds, whether it was ever given more
\* than its capacity, and an event of the document in each slot.
\* @type: $fqueue => Bool;
QueueTyped(q) ==
    /\ q.len \in Nat
    /\ q.over \in BOOLEAN
    /\ DocEventOK(q.s1)

\* The completions held of the calls that wait: each of a state of the
\* document, its events the document's.
\* @type: Seq($fawaited) => Bool;
AwaitedTyped(aw) ==
    \A i \in DOMAIN aw :
        /\ aw[i].state \in FlatStates
        /\ \A k \in DOMAIN aw[i].events : DocEventOK(aw[i].events[k])

\* The delayed sends, held as a queue holds its events.
\* @type: $fdelayed => Bool;
DelayedTyped(q) ==
    /\ q.len \in Nat
    /\ q.over \in BOOLEAN
    /\ PendingTyped(q.s1)
    /\ PendingTyped(q.s2)

\* Each variable holds a value of its type: a part a variable, and one a
\* sequence of what a step tells, each a candidate invariant Houdini may
\* drop alone (docs/adr/0156, D9).
\* @type: Bool;
TypedActive == active \in FlatConfigurations

\* @type: Bool;
TypedRecorded == recorded \in FlatHistoryValues

\* @type: Bool;
TypedData == DocDataOK(datamodel)

\* @type: Bool;
TypedInternalQueue == QueueTyped(internalQueue)

\* @type: Bool;
TypedExternalQueue == QueueTyped(externalQueue)

\* @type: Bool;
TypedDelayed == DelayedTyped(delayed)

\* @type: Bool;
TypedCurrentEvent == DocEventOK(currentEvent)

\* @type: Bool;
TypedPhase == phase \in {"start", "loop", "exit", "end"}

\* @type: Bool;
TypedExited == \A i \in DOMAIN told.exited : told.exited[i] \in FlatStates

\* @type: Bool;
TypedFired == \A i \in DOMAIN told.fired : told.fired[i] \in 1..Len(DocTransitions)

\* @type: Bool;
TypedEntered == \A i \in DOMAIN told.entered : told.entered[i] \in FlatStates

\* @type: Bool;
TypedCalled == \A i \in DOMAIN told.called : DocCallOK(told.called[i])

\* @type: Bool;
TypedArrived == arrived \in 0..MaxOutside

\* @type: Bool;
TypedOutcome == outcome \in {None, "Closed"}

\* @type: Bool;
TypedInvoking == invoking \subseteq DocInvokers

\* @type: Bool;
TypedServices == services \in DocServices

\* @type: Bool;
TypedAwaited == AwaitedTyped(awaited)

\* Every variable holds a value of its type.
\* @type: Bool;
VariablesTyped ==
    /\ TypedActive
    /\ TypedRecorded
    /\ TypedData
    /\ TypedInternalQueue
    /\ TypedExternalQueue
    /\ TypedDelayed
    /\ TypedCurrentEvent
    /\ TypedPhase
    /\ TypedExited
    /\ TypedFired
    /\ TypedEntered
    /\ TypedCalled
    /\ TypedArrived
    /\ TypedOutcome
    /\ TypedInvoking
    /\ TypedServices
    /\ TypedAwaited

\* No queue of events holds more than its capacity.
\* @type: Bool;
QueueBound == internalQueue.len <= QueueCapacity /\ externalQueue.len <= QueueCapacity

\* The delayed sends are no more than their capacity.
\* @type: Bool;
DelayedBound == delayed.len <= DelayedCapacity

\* The type invariant: every variable typed, and every bound held.
\* @type: Bool;
TypeOK == VariablesTyped /\ QueueBound /\ DelayedBound

====
