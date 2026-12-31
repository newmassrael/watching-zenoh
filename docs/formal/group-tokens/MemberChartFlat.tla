---- MODULE MemberChartFlat ----
\* The document sources/session/proposed/group_member.scxml as the tables of AppendixD.tla and Appendix D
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
\* module MemberChart instantiates AppendixD.tla over the same tables and checks
\* that every step of this one is Appendix D's (Refines).
\* sce-semantics-sha256: 28ebf1c2ffd509cf29df81ac447575929d00cf4b0e476e8d8a44820dd0db2631
EXTENDS DocumentTables, Effects, MemberChartAssumptions

(*
  @typeAlias: data = {reads: Bool, adrift: Bool, named: Bool, before: Bool, proved: Bool, here: Bool, answers: Bool, asks: Int, last: Bool, recent: Bool, said: Bool, partial: Bool, missing: Bool, tokens: Bool, owed: Bool, doubted: Bool, due: Str};
  @typeAlias: event =
          Ev_(UNIT)
        | Ev_answer_2eend({again: Bool, alone: Bool, held: Bool, ours: Bool, rest: Bool})
        | Ev_ask_2edue(UNIT)
        | Ev_beat_2eover(UNIT)
        | Ev_done_2estate_2eAwaited(UNIT)
        | Ev_done_2estate_2eDoubt(UNIT)
        | Ev_done_2estate_2eHere(UNIT)
        | Ev_done_2estate_2eKnowledge(UNIT)
        | Ev_done_2estate_2eLife(UNIT)
        | Ev_done_2estate_2eMember(UNIT)
        | Ev_done_2estate_2eNoWay(UNIT)
        | Ev_done_2estate_2eNone(UNIT)
        | Ev_done_2estate_2eRight(UNIT)
        | Ev_done_2estate_2eToAsk(UNIT)
        | Ev_done_2estate_2eWaiting(UNIT)
        | Ev_former_2eover(UNIT)
        | Ev_known_2eawaited(UNIT)
        | Ev_known_2eback(UNIT)
        | Ev_known_2eformer(UNIT)
        | Ev_known_2egone(UNIT)
        | Ev_known_2ehole(UNIT)
        | Ev_known_2ejoined(UNIT)
        | Ev_known_2emet(UNIT)
        | Ev_known_2eother(UNIT)
        | Ev_known_2eskipped(UNIT)
        | Ev_known_2estood(UNIT)
        | Ev_known_2eunknown(UNIT)
        | Ev_known_2eunproved(UNIT)
        | Ev_node_2eframe({far: Bool, life: Str, was: Str})
        | Ev_node_2ehole(UNIT)
        | Ev_node_2ejoin({awaited: Bool, far: Bool, first: Bool, life: Str, stood: Bool, was: Str})
        | Ev_node_2eleft(UNIT)
        | Ev_node_2esilent(UNIT)
        | Ev_row_2etaken(UNIT)
        | Ev_tokens_2eheard({stand: Bool})
        | Ev_window_2eover(UNIT)
        | Ev_word_2eend({here: Bool})
        | Ev_word_2etoken({asked: Bool, ours: Bool});
  @typeAlias: call =
          Call_await__end(UNIT)
        | Call_came(UNIT)
        | Call_doubt__life(UNIT)
        | Call_doubt__life__again(UNIT)
        | Call_drop__lines(UNIT)
        | Call_end__life(UNIT)
        | Call_end__line(UNIT)
        | Call_impossible(UNIT)
        | Call_keep__former(UNIT)
        | Call_lines__unsure(UNIT)
        | Call_say__ask(UNIT)
        | Call_settle__lines(UNIT)
        | Call_stand__line(UNIT)
        | Call_stand__old(UNIT)
        | Call_sweep__asked(UNIT)
        | Call_sweep__former(UNIT)
        | Call_sweep__rest(UNIT)
        | Call_tell__held(UNIT)
        | Call_went(UNIT);
  @typeAlias: services = Str -> Int;
*)
DocTypes == TRUE

\* Whether every lane writes the document's variables in the saved form
\* after each step, which a run trace of it says (docs/adr/0156, D17).
\* @type: Bool;
DocDataSaved == TRUE

(*
  @typeAlias: fconf = {s_Member: Bool, s_Life: Bool, s_None: Bool,
                       s_Here: Bool, s_Doubt: Bool, s_Knowledge: Bool,
                       s_Right: Bool, s_Awaited: Bool, s_ToAsk: Bool,
                       s_Waiting: Bool, s_NoWay: Bool};
  @typeAlias: fhist = Str -> $fconf;
  @typeAlias: fqueue = {len: Int, over: Bool, s1: $event, s2: $event,
                        s3: $event};
  @typeAlias: fdelayed = {len: Int, over: Bool, s1: $pending, s2: $pending,
                          s3: $pending, s4: $pending, s5: $pending,
                          s6: $pending, s7: $pending, s8: $pending,
                          s9: $pending, s10: $pending, s11: $pending,
                          s12: $pending, s13: $pending, s14: $pending,
                          s15: $pending, s16: $pending, s17: $pending,
                          s18: $pending, s19: $pending, s20: $pending,
                          s21: $pending, s22: $pending, s23: $pending,
                          s24: $pending, s25: $pending, s26: $pending,
                          s27: $pending, s28: $pending, s29: $pending,
                          s30: $pending, s31: $pending, s32: $pending};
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
FlatStates == {"Member", "Life", "None", "Here", "Doubt", "Knowledge", "Right", "Awaited", "ToAsk", "Waiting", "NoWay"}

\* @type: Set(Str);
FlatHistories == {}

\* The configuration no state of which is active.
\* @type: $fconf;
Inactive == [s_Member |-> FALSE, s_Life |-> FALSE, s_None |-> FALSE,
             s_Here |-> FALSE, s_Doubt |-> FALSE, s_Knowledge |-> FALSE,
             s_Right |-> FALSE, s_Awaited |-> FALSE, s_ToAsk |-> FALSE,
             s_Waiting |-> FALSE, s_NoWay |-> FALSE]

\* The history values of no history that has recorded.
\* @type: $fhist;
UnrecordedHistories == [h \in FlatHistories |-> Inactive]

\* The set of the states the configuration c holds.
\* @type: $fconf => Set(Str);
ConfSet(c) ==
    (IF c.s_Member THEN {"Member"} ELSE {})
    \cup (IF c.s_Life THEN {"Life"} ELSE {})
    \cup (IF c.s_None THEN {"None"} ELSE {})
    \cup (IF c.s_Here THEN {"Here"} ELSE {})
    \cup (IF c.s_Doubt THEN {"Doubt"} ELSE {})
    \cup (IF c.s_Knowledge THEN {"Knowledge"} ELSE {})
    \cup (IF c.s_Right THEN {"Right"} ELSE {})
    \cup (IF c.s_Awaited THEN {"Awaited"} ELSE {})
    \cup (IF c.s_ToAsk THEN {"ToAsk"} ELSE {})
    \cup (IF c.s_Waiting THEN {"Waiting"} ELSE {})
    \cup (IF c.s_NoWay THEN {"NoWay"} ELSE {})

\* The configuration that holds the states of the set states, as
\* the document's conditions and blocks read it.
\* @type: Set(Str) => $fconf;
ConfRecord(states) == [s_Member |-> "Member" \in states,
                       s_Life |-> "Life" \in states,
                       s_None |-> "None" \in states,
                       s_Here |-> "Here" \in states,
                       s_Doubt |-> "Doubt" \in states,
                       s_Knowledge |-> "Knowledge" \in states,
                       s_Right |-> "Right" \in states,
                       s_Awaited |-> "Awaited" \in states,
                       s_ToAsk |-> "ToAsk" \in states,
                       s_Waiting |-> "Waiting" \in states,
                       s_NoWay |-> "NoWay" \in states]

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
DocStates == {"Member", "Life", "None", "Here", "Doubt", "Knowledge", "Right",
              "Awaited", "ToAsk", "Waiting", "NoWay"}

\* @type: Seq(Str);
DocOrder == <<"Member", "Life", "None", "Here", "Doubt", "Knowledge", "Right",
              "Awaited", "ToAsk", "Waiting", "NoWay">>

\* @type: Str -> Str;
DocKind == [s \in DocStates |->
    CASE s = "Member" -> "parallel"
      [] OTHER -> "state"]

\* @type: Str -> Str;
DocParent == [s \in DocStates |->
    CASE s \in {"Life", "Knowledge"} -> "Member"
      [] s \in {"None", "Here", "Doubt"} -> "Life"
      [] s \in {"Right", "Awaited", "ToAsk", "Waiting", "NoWay"} -> "Knowledge"
      [] OTHER -> Root]

\* @type: Str -> Str;
DocHistoryType == [h \in {} |-> "shallow"]

\* @type: Seq($row);
DocTransitions == <<
    InternalTransition("Life", {<<"node", "frame">>}, NoCond, <<>>, "states.Life.transitions[0]"),
    InternalTransition("Life", {<<"node", "hole">>}, NoCond, <<>>, "states.Life.transitions[1]"),
    InternalTransition("Life", {<<"node", "left">>}, NoCond, <<>>, "states.Life.transitions[2]"),
    InternalTransition("Life", {<<"node", "silent">>}, NoCond, <<>>, "states.Life.transitions[3]"),
    InternalTransition("Life", {<<"row", "taken">>}, NoCond, <<>>, "states.Life.transitions[4]"),
    Transition("None", {<<"node", "join">>}, "_event.data.life === Verdict.unknown_named && _event.data.first on node.join", <<"Here">>, "states.None.transitions[0]"),
    Transition("None", {<<"node", "join">>}, "_event.data.life === Verdict.unknown_named && _event.data.stood && _event.data.awaited on node.join", <<"Here">>, "states.None.transitions[1]"),
    Transition("None", {<<"node", "join">>}, "_event.data.life === Verdict.unknown_named && _event.data.stood on node.join", <<"Here">>, "states.None.transitions[2]"),
    Transition("None", {<<"node", "join">>}, "_event.data.life === Verdict.unknown_named on node.join", <<"Here">>, "states.None.transitions[3]"),
    Transition("None", {<<"node", "join">>}, "_event.data.first on node.join", <<"Here">>, "states.None.transitions[4]"),
    Transition("None", {<<"node", "join">>}, "_event.data.stood && _event.data.awaited on node.join", <<"Here">>, "states.None.transitions[5]"),
    Transition("None", {<<"node", "join">>}, "_event.data.stood on node.join", <<"Here">>, "states.None.transitions[6]"),
    Transition("None", {<<"node", "join">>}, NoCond, <<"Here">>, "states.None.transitions[7]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life === Verdict.before on node.join", <<>>, NoContent),
    Transition("Here", {<<"node", "join">>}, "_event.data.life === Verdict.other && _event.data.first on node.join", <<>>, "states.Here.transitions[1]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life === Verdict.other on node.join", <<>>, "states.Here.transitions[2]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life === Verdict.unknown_named && _event.data.first on node.join", <<>>, "states.Here.transitions[3]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life === Verdict.unknown_named on node.join", <<>>, "states.Here.transitions[4]"),
    Transition("Here", {<<"node", "join">>}, "!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join", <<>>, "states.Here.transitions[5]"),
    Transition("Here", {<<"node", "join">>}, "!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join", <<>>, "states.Here.transitions[6]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join", <<>>, "states.Here.transitions[7]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join", <<>>, "states.Here.transitions[8]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life !== Verdict.same && _event.data.was === Verdict.same on node.join", <<>>, "states.Here.transitions[9]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.join", <<>>, "states.Here.transitions[10]"),
    Transition("Here", {<<"node", "join">>}, "_event.data.life === Verdict.same_missed on node.join", <<>>, "states.Here.transitions[11]"),
    Transition("Here", {<<"node", "join">>}, "adrift || _event.data.life === Verdict.same_skipped on node.join", <<>>, "states.Here.transitions[12]"),
    Transition("Here", {<<"node", "join">>}, NoCond, <<>>, "states.Here.transitions[13]"),
    Transition("Here", {<<"node", "frame">>}, "named && before && (adrift || _event.data.life !== Verdict.same) on node.frame", <<>>, "states.Here.transitions[14]"),
    Transition("Here", {<<"node", "frame">>}, "_event.data.life === Verdict.unknown && (named || _event.data.was === Verdict.unknown) on node.frame", <<>>, "states.Here.transitions[15]"),
    Transition("Here", {<<"node", "frame">>}, "_event.data.life !== Verdict.same && _event.data.was === Verdict.same on node.frame", <<>>, "states.Here.transitions[16]"),
    Transition("Here", {<<"node", "frame">>}, "_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.frame", <<>>, "states.Here.transitions[17]"),
    Transition("Here", {<<"node", "frame">>}, "named && _event.data.life === Verdict.same_missed on node.frame", <<>>, "states.Here.transitions[18]"),
    Transition("Here", {<<"node", "frame">>}, "_event.data.life === Verdict.same_missed on node.frame", <<>>, "states.Here.transitions[19]"),
    Transition("Here", {<<"node", "frame">>}, NoCond, <<>>, "states.Here.transitions[20]"),
    Transition("Here", {<<"node", "hole">>}, NoCond, <<>>, "states.Here.transitions[21]"),
    Transition("Here", {<<"node", "left">>}, NoCond, <<"None">>, "states.Here.transitions[22]"),
    Transition("Here", {<<"node", "silent">>}, NoCond, <<"Doubt">>, NoContent),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life === Verdict.before on node.join", <<>>, NoContent),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life === Verdict.other && _event.data.first on node.join", <<"Here">>, "states.Doubt.transitions[1]"),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life === Verdict.other on node.join", <<"Here">>, "states.Doubt.transitions[2]"),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life === Verdict.unknown_named && _event.data.first on node.join", <<"Here">>, "states.Doubt.transitions[3]"),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life === Verdict.unknown_named on node.join", <<"Here">>, "states.Doubt.transitions[4]"),
    Transition("Doubt", {<<"node", "join">>}, "!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join", <<"Here">>, "states.Doubt.transitions[5]"),
    Transition("Doubt", {<<"node", "join">>}, "!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join", <<"Here">>, "states.Doubt.transitions[6]"),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join", <<"Here">>, "states.Doubt.transitions[7]"),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join", <<"Here">>, "states.Doubt.transitions[8]"),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life !== Verdict.same && _event.data.was === Verdict.same && !_event.data.far on node.join", <<"Here">>, "states.Doubt.transitions[9]"),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.join", <<"Here">>, "states.Doubt.transitions[10]"),
    Transition("Doubt", {<<"node", "join">>}, "_event.data.far || _event.data.life === Verdict.same_missed on node.join", <<"Here">>, "states.Doubt.transitions[11]"),
    Transition("Doubt", {<<"node", "join">>}, "adrift || _event.data.life === Verdict.same_skipped on node.join", <<"Here">>, "states.Doubt.transitions[12]"),
    Transition("Doubt", {<<"node", "join">>}, NoCond, <<"Here">>, "states.Doubt.transitions[13]"),
    Transition("Doubt", {<<"node", "frame">>}, "named && before && (adrift || _event.data.life !== Verdict.same) on node.frame", <<>>, "states.Doubt.transitions[14]"),
    Transition("Doubt", {<<"node", "frame">>}, "_event.data.life === Verdict.unknown && (named || _event.data.was === Verdict.unknown) on node.frame", <<>>, "states.Doubt.transitions[15]"),
    Transition("Doubt", {<<"node", "frame">>}, "_event.data.life !== Verdict.same && _event.data.was === Verdict.same && !_event.data.far on node.frame", <<"Here">>, "states.Doubt.transitions[16]"),
    Transition("Doubt", {<<"node", "frame">>}, "_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.frame", <<"Here">>, "states.Doubt.transitions[17]"),
    Transition("Doubt", {<<"node", "frame">>}, "named && !_event.data.far && _event.data.life === Verdict.same_missed on node.frame", <<"Here">>, "states.Doubt.transitions[18]"),
    Transition("Doubt", {<<"node", "frame">>}, "_event.data.far || _event.data.life === Verdict.same_missed on node.frame", <<"Here">>, "states.Doubt.transitions[19]"),
    Transition("Doubt", {<<"node", "frame">>}, NoCond, <<"Here">>, "states.Doubt.transitions[20]"),
    Transition("Doubt", {<<"node", "hole">>}, NoCond, <<>>, NoContent),
    Transition("Doubt", {<<"node", "left">>}, NoCond, <<"None">>, "states.Doubt.transitions[22]"),
    Transition("Doubt", {<<"row", "taken">>}, NoCond, <<"None">>, "states.Doubt.transitions[23]"),
    InternalTransition("Knowledge", {<<"known", "back">>}, NoCond, <<"ToAsk">>, "states.Knowledge.transitions[0]"),
    InternalTransition("Knowledge", {<<"known", "met">>}, NoCond, <<>>, "states.Knowledge.transitions[1]"),
    InternalTransition("Knowledge", {<<"known", "stood">>}, NoCond, <<"ToAsk">>, "states.Knowledge.transitions[2]"),
    InternalTransition("Knowledge", {<<"known", "awaited">>}, NoCond, <<>>, "states.Knowledge.transitions[3]"),
    InternalTransition("Knowledge", {<<"known", "unknown">>}, NoCond, <<"Right">>, "states.Knowledge.transitions[4]"),
    InternalTransition("Knowledge", {<<"known", "unproved">>}, NoCond, <<"Right">>, "states.Knowledge.transitions[5]"),
    InternalTransition("Knowledge", {<<"known", "other">>}, "recent", <<"ToAsk">>, "states.Knowledge.transitions[6]"),
    InternalTransition("Knowledge", {<<"known", "other">>}, NoCond, <<"Right">>, "states.Knowledge.transitions[7]"),
    InternalTransition("Knowledge", {<<"known", "former">>}, NoCond, <<>>, "states.Knowledge.transitions[8]"),
    InternalTransition("Knowledge", {<<"known", "hole">>}, NoCond, <<"ToAsk">>, "states.Knowledge.transitions[9]"),
    InternalTransition("Knowledge", {<<"known", "skipped">>}, NoCond, <<>>, NoContent),
    InternalTransition("Knowledge", {<<"known", "joined">>}, "recent", <<>>, "states.Knowledge.transitions[11]"),
    InternalTransition("Knowledge", {<<"known", "joined">>}, NoCond, <<>>, NoContent),
    InternalTransition("Knowledge", {<<"known", "gone">>}, NoCond, <<"Right">>, "states.Knowledge.transitions[13]"),
    InternalTransition("Knowledge", {<<"word", "token">>}, "(answers || _event.data.ours) && _event.data.asked && partial && !missing on word.token", <<>>, "states.Knowledge.transitions[14]"),
    InternalTransition("Knowledge", {<<"word", "token">>}, "answers || _event.data.ours on word.token", <<>>, "states.Knowledge.transitions[15]"),
    InternalTransition("Knowledge", {<<"word", "token">>}, "_event.data.asked && partial && !missing on word.token", <<>>, "states.Knowledge.transitions[16]"),
    InternalTransition("Knowledge", {<<"word", "token">>}, NoCond, <<>>, "states.Knowledge.transitions[17]"),
    InternalTransition("Knowledge", {<<"word", "end">>}, "_event.data.here || named on word.end", <<>>, "states.Knowledge.transitions[18]"),
    InternalTransition("Knowledge", {<<"word", "end">>}, NoCond, <<"ToAsk">>, "states.Knowledge.transitions[19]"),
    InternalTransition("Knowledge", {<<"answer", "end">>}, "_event.data.held on answer.end", <<>>, "states.Knowledge.transitions[20]"),
    InternalTransition("Knowledge", {<<"answer", "end">>}, NoCond, <<>>, NoContent),
    InternalTransition("Knowledge", {<<"former", "over">>}, "!named", <<>>, "states.Knowledge.transitions[22]"),
    InternalTransition("Knowledge", {<<"former", "over">>}, NoCond, <<>>, NoContent),
    InternalTransition("Knowledge", {<<"ask", "due">>}, NoCond, <<>>, NoContent),
    InternalTransition("Knowledge", {<<"window", "over">>}, NoCond, <<>>, NoContent),
    InternalTransition("Knowledge", {<<"beat", "over">>}, NoCond, <<>>, NoContent),
    InternalTransition("Knowledge", {<<"tokens", "heard">>}, "_event.data.stand && owed on tokens.heard", <<"ToAsk">>, NoContent),
    InternalTransition("Knowledge", {<<"tokens", "heard">>}, "_event.data.stand on tokens.heard", <<>>, "states.Knowledge.transitions[28]"),
    InternalTransition("Knowledge", {<<"tokens", "heard">>}, NoCond, <<>>, NoContent),
    Transition("Right", {<<"known", "back">>}, NoCond, <<>>, "states.Right.transitions[0]"),
    Transition("Right", {<<"known", "former">>}, "doubted", <<"ToAsk">>, "states.Right.transitions[1]"),
    Transition("Right", {<<"former", "over">>}, "named && doubted", <<"ToAsk">>, "states.Right.transitions[2]"),
    Transition("Right", {<<"answer", "end">>}, "_event.data.ours && _event.data.rest on answer.end", <<>>, "states.Right.transitions[3]"),
    Transition("Right", {<<"answer", "end">>}, "_event.data.ours && _event.data.again on answer.end", <<>>, "states.Right.transitions[4]"),
    Transition("Right", {<<"tokens", "heard">>}, "said && partial && missing", <<"ToAsk">>, NoContent),
    Transition("Right", {<<"tokens", "heard">>}, "_event.data.stand && partial on tokens.heard", <<"Awaited">>, "states.Right.transitions[6]"),
    Transition("Right", {<<"tokens", "heard">>}, NoCond, <<>>, NoContent),
    Transition("Awaited", {<<"known", "skipped">>}, NoCond, <<"ToAsk">>, NoContent),
    Transition("Awaited", {<<"answer", "end">>}, "_event.data.held on answer.end", <<"Right">>, "states.Awaited.transitions[1]"),
    Transition("Awaited", {<<"window", "over">>}, "here", <<"ToAsk">>, NoContent),
    Transition("ToAsk", {<<"ask", "due">>}, "here && asks < 4", <<"Waiting">>, "states.ToAsk.transitions[0]"),
    Transition("ToAsk", {<<"beat", "over">>}, "asks >= 4", <<"ToAsk">>, "states.ToAsk.transitions[1]"),
    Transition("Waiting", {<<"known", "skipped">>}, NoCond, <<"ToAsk">>, NoContent),
    Transition("Waiting", {<<"tokens", "heard">>}, "said && missing", <<"ToAsk">>, NoContent),
    Transition("Waiting", {<<"answer", "end">>}, "_event.data.ours && _event.data.alone && owed on answer.end", <<"Awaited">>, "states.Waiting.transitions[2]"),
    Transition("Waiting", {<<"answer", "end">>}, "_event.data.ours && _event.data.alone on answer.end", <<"Right">>, "states.Waiting.transitions[3]"),
    Transition("Waiting", {<<"answer", "end">>}, "_event.data.ours && _event.data.rest on answer.end", <<>>, "states.Waiting.transitions[4]"),
    Transition("Waiting", {<<"answer", "end">>}, "_event.data.ours && (_event.data.again || answers) on answer.end", <<"Right">>, "states.Waiting.transitions[5]"),
    Transition("Waiting", {<<"answer", "end">>}, "_event.data.ours on answer.end", <<>>, "states.Waiting.transitions[6]"),
    Transition("Waiting", {<<"window", "over">>}, "here && (answers || (asks < 4 && !last))", <<"ToAsk">>, "states.Waiting.transitions[7]"),
    Transition("Waiting", {<<"window", "over">>}, "here", <<"NoWay">>, "states.Waiting.transitions[8]"),
    Transition("NoWay", {<<"answer", "end">>}, "_event.data.ours && _event.data.alone && owed on answer.end", <<"Awaited">>, "states.NoWay.transitions[0]"),
    Transition("NoWay", {<<"answer", "end">>}, "_event.data.ours && _event.data.alone on answer.end", <<"Right">>, "states.NoWay.transitions[1]"),
    Transition("NoWay", {<<"answer", "end">>}, "_event.data.ours && _event.data.rest on answer.end", <<>>, "states.NoWay.transitions[2]"),
    Transition("NoWay", {<<"answer", "end">>}, "_event.data.ours && (_event.data.again || answers) on answer.end", <<"Right">>, "states.NoWay.transitions[3]"),
    Transition("NoWay", {<<"beat", "over">>}, NoCond, <<>>, "states.NoWay.transitions[4]"),
    Transition("NoWay", {<<"tokens", "heard">>}, "said && missing", <<"ToAsk">>, NoContent),
    Transition("NoWay", {<<"tokens", "heard">>}, "_event.data.stand && !owed on tokens.heard", <<"Awaited">>, "states.NoWay.transitions[6]"),
    Initial("Life", <<"None">>, NoContent),
    Initial("Knowledge", <<"Right">>, NoContent),
    Initial(Root, <<"Member">>, NoContent)
>>

\* @type: Str -> Seq(Str);
DocOnEntry == [s \in DocStates |->
    CASE s = "Here" -> <<"onentry Here">>
      [] s = "Right" -> <<"onentry Right">>
      [] s = "Awaited" -> <<"onentry Awaited">>
      [] s = "ToAsk" -> <<"onentry ToAsk">>
      [] s = "Waiting" -> <<"onentry Waiting">>
      [] s = "NoWay" -> <<"onentry NoWay">>
      [] OTHER -> <<>>]

\* @type: Str -> Seq(Str);
DocOnExit == [s \in DocStates |->
    CASE s = "Here" -> <<"onexit Here">>
      [] OTHER -> <<>>]

\* @type: $data;
DocData0 == [reads |-> FALSE, adrift |-> FALSE, named |-> FALSE, before |-> FALSE, proved |-> FALSE, here |-> FALSE, answers |-> FALSE, asks |-> 0, last |-> FALSE, recent |-> FALSE, said |-> FALSE, partial |-> FALSE, missing |-> FALSE, tokens |-> FALSE, owed |-> FALSE, doubted |-> FALSE, due |-> "none"]

\* @type: Str;
DocBindData == "datamodel"

\* @type: (Bool, $data) => Set($data);
DocSample(start, d) == {d}

\* @type: $data => Bool;
DocDataOK(d) == d.reads \in BOOLEAN /\ d.adrift \in BOOLEAN /\ d.named \in BOOLEAN /\ d.before \in BOOLEAN /\ d.proved \in BOOLEAN /\ d.here \in BOOLEAN /\ d.answers \in BOOLEAN /\ InWidth("uint8", d.asks) /\ d.last \in BOOLEAN /\ d.recent \in BOOLEAN /\ d.said \in BOOLEAN /\ d.partial \in BOOLEAN /\ d.missing \in BOOLEAN /\ d.tokens \in BOOLEAN /\ d.owed \in BOOLEAN /\ d.doubted \in BOOLEAN /\ d.due \in {"none", "ask", "window", "beat"}

\* @type: Set(Str);
DocEventTags == {"Ev_", "Ev_answer_2eend", "Ev_ask_2edue", "Ev_beat_2eover",
                 "Ev_done_2estate_2eAwaited", "Ev_done_2estate_2eDoubt",
                 "Ev_done_2estate_2eHere", "Ev_done_2estate_2eKnowledge",
                 "Ev_done_2estate_2eLife", "Ev_done_2estate_2eMember",
                 "Ev_done_2estate_2eNoWay", "Ev_done_2estate_2eNone",
                 "Ev_done_2estate_2eRight", "Ev_done_2estate_2eToAsk",
                 "Ev_done_2estate_2eWaiting", "Ev_former_2eover",
                 "Ev_known_2eawaited", "Ev_known_2eback", "Ev_known_2eformer",
                 "Ev_known_2egone", "Ev_known_2ehole", "Ev_known_2ejoined",
                 "Ev_known_2emet", "Ev_known_2eother", "Ev_known_2eskipped",
                 "Ev_known_2estood", "Ev_known_2eunknown",
                 "Ev_known_2eunproved", "Ev_node_2eframe", "Ev_node_2ehole",
                 "Ev_node_2ejoin", "Ev_node_2eleft", "Ev_node_2esilent",
                 "Ev_row_2etaken", "Ev_tokens_2eheard", "Ev_window_2eover",
                 "Ev_word_2eend", "Ev_word_2etoken"}

\* @type: Str -> Seq(Str);
DocEventName == [t \in DocEventTags |->
    CASE t = "Ev_answer_2eend" -> <<"answer", "end">>
      [] t = "Ev_ask_2edue" -> <<"ask", "due">>
      [] t = "Ev_beat_2eover" -> <<"beat", "over">>
      [] t = "Ev_done_2estate_2eAwaited" -> <<"done", "state", "Awaited">>
      [] t = "Ev_done_2estate_2eDoubt" -> <<"done", "state", "Doubt">>
      [] t = "Ev_done_2estate_2eHere" -> <<"done", "state", "Here">>
      [] t = "Ev_done_2estate_2eKnowledge" -> <<"done", "state", "Knowledge">>
      [] t = "Ev_done_2estate_2eLife" -> <<"done", "state", "Life">>
      [] t = "Ev_done_2estate_2eMember" -> <<"done", "state", "Member">>
      [] t = "Ev_done_2estate_2eNoWay" -> <<"done", "state", "NoWay">>
      [] t = "Ev_done_2estate_2eNone" -> <<"done", "state", "None">>
      [] t = "Ev_done_2estate_2eRight" -> <<"done", "state", "Right">>
      [] t = "Ev_done_2estate_2eToAsk" -> <<"done", "state", "ToAsk">>
      [] t = "Ev_done_2estate_2eWaiting" -> <<"done", "state", "Waiting">>
      [] t = "Ev_former_2eover" -> <<"former", "over">>
      [] t = "Ev_known_2eawaited" -> <<"known", "awaited">>
      [] t = "Ev_known_2eback" -> <<"known", "back">>
      [] t = "Ev_known_2eformer" -> <<"known", "former">>
      [] t = "Ev_known_2egone" -> <<"known", "gone">>
      [] t = "Ev_known_2ehole" -> <<"known", "hole">>
      [] t = "Ev_known_2ejoined" -> <<"known", "joined">>
      [] t = "Ev_known_2emet" -> <<"known", "met">>
      [] t = "Ev_known_2eother" -> <<"known", "other">>
      [] t = "Ev_known_2eskipped" -> <<"known", "skipped">>
      [] t = "Ev_known_2estood" -> <<"known", "stood">>
      [] t = "Ev_known_2eunknown" -> <<"known", "unknown">>
      [] t = "Ev_known_2eunproved" -> <<"known", "unproved">>
      [] t = "Ev_node_2eframe" -> <<"node", "frame">>
      [] t = "Ev_node_2ehole" -> <<"node", "hole">>
      [] t = "Ev_node_2ejoin" -> <<"node", "join">>
      [] t = "Ev_node_2eleft" -> <<"node", "left">>
      [] t = "Ev_node_2esilent" -> <<"node", "silent">>
      [] t = "Ev_row_2etaken" -> <<"row", "taken">>
      [] t = "Ev_tokens_2eheard" -> <<"tokens", "heard">>
      [] t = "Ev_window_2eover" -> <<"window", "over">>
      [] t = "Ev_word_2eend" -> <<"word", "end">>
      [] t = "Ev_word_2etoken" -> <<"word", "token">>
      [] OTHER -> <<>>]

\* @type: $event;
DocNoEvent == Variant("Ev_", UNIT)

\* @type: Str -> $event;
DocDone == [s \in DocStates |->
    CASE s = "Member" -> Variant("Ev_done_2estate_2eMember", UNIT)
      [] s = "Life" -> Variant("Ev_done_2estate_2eLife", UNIT)
      [] s = "None" -> Variant("Ev_done_2estate_2eNone", UNIT)
      [] s = "Here" -> Variant("Ev_done_2estate_2eHere", UNIT)
      [] s = "Doubt" -> Variant("Ev_done_2estate_2eDoubt", UNIT)
      [] s = "Knowledge" -> Variant("Ev_done_2estate_2eKnowledge", UNIT)
      [] s = "Right" -> Variant("Ev_done_2estate_2eRight", UNIT)
      [] s = "Awaited" -> Variant("Ev_done_2estate_2eAwaited", UNIT)
      [] s = "ToAsk" -> Variant("Ev_done_2estate_2eToAsk", UNIT)
      [] s = "Waiting" -> Variant("Ev_done_2estate_2eWaiting", UNIT)
      [] s = "NoWay" -> Variant("Ev_done_2estate_2eNoWay", UNIT)
      [] OTHER -> DocNoEvent]

\* @type: Str -> Set(Str);
DocTakers == [t \in {} |-> {}]

\* @type: $event => Bool;
DocEventOK(e) == VariantTag(e) \in DocEventTags /\ (VariantTag(e) = "Ev_answer_2eend" => (VariantGetUnsafe("Ev_answer_2eend", e).ours \in BOOLEAN /\ VariantGetUnsafe("Ev_answer_2eend", e).again \in BOOLEAN /\ VariantGetUnsafe("Ev_answer_2eend", e).rest \in BOOLEAN /\ VariantGetUnsafe("Ev_answer_2eend", e).alone \in BOOLEAN /\ VariantGetUnsafe("Ev_answer_2eend", e).held \in BOOLEAN)) /\ (VariantTag(e) = "Ev_node_2eframe" => (VariantGetUnsafe("Ev_node_2eframe", e).life \in {"same", "same_missed", "unknown", "same_skipped", "other", "before", "unknown_named"} /\ VariantGetUnsafe("Ev_node_2eframe", e).was \in {"same", "same_missed", "unknown", "same_skipped", "other", "before", "unknown_named"} /\ VariantGetUnsafe("Ev_node_2eframe", e).far \in BOOLEAN)) /\ (VariantTag(e) = "Ev_node_2ejoin" => (VariantGetUnsafe("Ev_node_2ejoin", e).life \in {"same", "same_missed", "unknown", "same_skipped", "other", "before", "unknown_named"} /\ VariantGetUnsafe("Ev_node_2ejoin", e).was \in {"same", "same_missed", "unknown", "same_skipped", "other", "before", "unknown_named"} /\ VariantGetUnsafe("Ev_node_2ejoin", e).far \in BOOLEAN /\ VariantGetUnsafe("Ev_node_2ejoin", e).first \in BOOLEAN /\ VariantGetUnsafe("Ev_node_2ejoin", e).stood \in BOOLEAN /\ VariantGetUnsafe("Ev_node_2ejoin", e).awaited \in BOOLEAN)) /\ (VariantTag(e) = "Ev_tokens_2eheard" => (VariantGetUnsafe("Ev_tokens_2eheard", e).stand \in BOOLEAN)) /\ (VariantTag(e) = "Ev_word_2eend" => (VariantGetUnsafe("Ev_word_2eend", e).here \in BOOLEAN)) /\ (VariantTag(e) = "Ev_word_2etoken" => (VariantGetUnsafe("Ev_word_2etoken", e).ours \in BOOLEAN /\ VariantGetUnsafe("Ev_word_2etoken", e).asked \in BOOLEAN))

\* @type: $call => Bool;
DocCallOK(c) == VariantTag(c) \in {"Call_await__end", "Call_came", "Call_doubt__life", "Call_doubt__life__again", "Call_drop__lines", "Call_end__life", "Call_end__line", "Call_impossible", "Call_keep__former", "Call_lines__unsure", "Call_say__ask", "Call_settle__lines", "Call_stand__line", "Call_stand__old", "Call_sweep__asked", "Call_sweep__former", "Call_sweep__rest", "Call_tell__held", "Call_went"}

\* @type: (Str, $data, $event, $fconf) => {holds: Bool, raise: Seq($event), cut: Bool};
DocGuard(cond, data, event, conf) ==
    CASE cond = "_event.data.life === Verdict.unknown_named && _event.data.first on node.join" -> Holds(((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "unknown_named") /\ VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).first))
      [] cond = "_event.data.life === Verdict.unknown_named && _event.data.stood && _event.data.awaited on node.join" -> Holds((((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "unknown_named") /\ VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).stood) /\ VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).awaited))
      [] cond = "_event.data.life === Verdict.unknown_named && _event.data.stood on node.join" -> Holds(((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "unknown_named") /\ VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).stood))
      [] cond = "_event.data.life === Verdict.unknown_named on node.join" -> Holds((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "unknown_named"))
      [] cond = "_event.data.first on node.join" -> Holds(VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).first)
      [] cond = "_event.data.stood && _event.data.awaited on node.join" -> Holds((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).stood /\ VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).awaited))
      [] cond = "_event.data.stood on node.join" -> Holds(VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).stood)
      [] cond = "_event.data.life === Verdict.before on node.join" -> Holds((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "before"))
      [] cond = "_event.data.life === Verdict.other && _event.data.first on node.join" -> Holds(((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "other") /\ VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).first))
      [] cond = "_event.data.life === Verdict.other on node.join" -> Holds((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "other"))
      [] cond = "!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join" -> Holds(((((~data.proved) /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "unknown")) /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).was = "unknown")) /\ VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).first))
      [] cond = "!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join" -> Holds((((~data.proved) /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "unknown")) /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).was = "unknown")))
      [] cond = "_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join" -> Holds((((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "unknown") /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).was = "unknown")) /\ VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).first))
      [] cond = "_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join" -> Holds(((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "unknown") /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).was = "unknown")))
      [] cond = "_event.data.life !== Verdict.same && _event.data.was === Verdict.same on node.join" -> Holds(((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life # "same") /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).was = "same")))
      [] cond = "_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.join" -> Holds(((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life # "same") /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).was # "unknown")))
      [] cond = "_event.data.life === Verdict.same_missed on node.join" -> Holds((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "same_missed"))
      [] cond = "adrift || _event.data.life === Verdict.same_skipped on node.join" -> Holds((data.adrift \/ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "same_skipped")))
      [] cond = "named && before && (adrift || _event.data.life !== Verdict.same) on node.frame" -> Holds(((data.named /\ data.before) /\ (data.adrift \/ (VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life # "same"))))
      [] cond = "_event.data.life === Verdict.unknown && (named || _event.data.was === Verdict.unknown) on node.frame" -> Holds(((VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life = "unknown") /\ (data.named \/ (VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).was = "unknown"))))
      [] cond = "_event.data.life !== Verdict.same && _event.data.was === Verdict.same on node.frame" -> Holds(((VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life # "same") /\ (VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).was = "same")))
      [] cond = "_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.frame" -> Holds(((VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life # "same") /\ (VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).was # "unknown")))
      [] cond = "named && _event.data.life === Verdict.same_missed on node.frame" -> Holds((data.named /\ (VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life = "same_missed")))
      [] cond = "_event.data.life === Verdict.same_missed on node.frame" -> Holds((VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life = "same_missed"))
      [] cond = "_event.data.life !== Verdict.same && _event.data.was === Verdict.same && !_event.data.far on node.join" -> Holds((((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life # "same") /\ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).was = "same")) /\ (~VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).far)))
      [] cond = "_event.data.far || _event.data.life === Verdict.same_missed on node.join" -> Holds((VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).far \/ (VariantGetOrElse("Ev_node_2ejoin", event, [life |-> "same", was |-> "same", far |-> FALSE, first |-> FALSE, stood |-> FALSE, awaited |-> FALSE]).life = "same_missed")))
      [] cond = "_event.data.life !== Verdict.same && _event.data.was === Verdict.same && !_event.data.far on node.frame" -> Holds((((VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life # "same") /\ (VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).was = "same")) /\ (~VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).far)))
      [] cond = "named && !_event.data.far && _event.data.life === Verdict.same_missed on node.frame" -> Holds(((data.named /\ (~VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).far)) /\ (VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life = "same_missed")))
      [] cond = "_event.data.far || _event.data.life === Verdict.same_missed on node.frame" -> Holds((VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).far \/ (VariantGetOrElse("Ev_node_2eframe", event, [life |-> "same", was |-> "same", far |-> FALSE]).life = "same_missed")))
      [] cond = "recent" -> Holds(data.recent)
      [] cond = "(answers || _event.data.ours) && _event.data.asked && partial && !missing on word.token" -> Holds(((((data.answers \/ VariantGetOrElse("Ev_word_2etoken", event, [ours |-> FALSE, asked |-> FALSE]).ours) /\ VariantGetOrElse("Ev_word_2etoken", event, [ours |-> FALSE, asked |-> FALSE]).asked) /\ data.partial) /\ (~data.missing)))
      [] cond = "answers || _event.data.ours on word.token" -> Holds((data.answers \/ VariantGetOrElse("Ev_word_2etoken", event, [ours |-> FALSE, asked |-> FALSE]).ours))
      [] cond = "_event.data.asked && partial && !missing on word.token" -> Holds(((VariantGetOrElse("Ev_word_2etoken", event, [ours |-> FALSE, asked |-> FALSE]).asked /\ data.partial) /\ (~data.missing)))
      [] cond = "_event.data.here || named on word.end" -> Holds((VariantGetOrElse("Ev_word_2eend", event, [here |-> FALSE]).here \/ data.named))
      [] cond = "_event.data.held on answer.end" -> Holds(VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).held)
      [] cond = "!named" -> Holds((~data.named))
      [] cond = "_event.data.stand && owed on tokens.heard" -> Holds((VariantGetOrElse("Ev_tokens_2eheard", event, [stand |-> FALSE]).stand /\ data.owed))
      [] cond = "_event.data.stand on tokens.heard" -> Holds(VariantGetOrElse("Ev_tokens_2eheard", event, [stand |-> FALSE]).stand)
      [] cond = "doubted" -> Holds(data.doubted)
      [] cond = "named && doubted" -> Holds((data.named /\ data.doubted))
      [] cond = "_event.data.ours && _event.data.rest on answer.end" -> Holds((VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).ours /\ VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).rest))
      [] cond = "_event.data.ours && _event.data.again on answer.end" -> Holds((VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).ours /\ VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).again))
      [] cond = "said && partial && missing" -> Holds(((data.said /\ data.partial) /\ data.missing))
      [] cond = "_event.data.stand && partial on tokens.heard" -> Holds((VariantGetOrElse("Ev_tokens_2eheard", event, [stand |-> FALSE]).stand /\ data.partial))
      [] cond = "here" -> Holds(data.here)
      [] cond = "here && asks < 4" -> Holds((data.here /\ (data.asks < 4)))
      [] cond = "asks >= 4" -> Holds((data.asks >= 4))
      [] cond = "said && missing" -> Holds((data.said /\ data.missing))
      [] cond = "_event.data.ours && _event.data.alone && owed on answer.end" -> Holds(((VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).ours /\ VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).alone) /\ data.owed))
      [] cond = "_event.data.ours && _event.data.alone on answer.end" -> Holds((VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).ours /\ VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).alone))
      [] cond = "_event.data.ours && (_event.data.again || answers) on answer.end" -> Holds((VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).ours /\ (VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).again \/ data.answers)))
      [] cond = "_event.data.ours on answer.end" -> Holds(VariantGetOrElse("Ev_answer_2eend", event, [ours |-> FALSE, again |-> FALSE, rest |-> FALSE, alone |-> FALSE, held |-> FALSE]).ours)
      [] cond = "here && (answers || (asks < 4 && !last))" -> Holds((data.here /\ (data.answers \/ ((data.asks < 4) /\ (~data.last)))))
      [] cond = "_event.data.stand && !owed on tokens.heard" -> Holds((VariantGetOrElse("Ev_tokens_2eheard", event, [stand |-> FALSE]).stand /\ (~data.owed)))
      [] OTHER -> Holds(FALSE)

\* @type: (Str, $data, $event, $fconf, Seq($pending)) => {data: $data, raise: Seq($event), send: Seq($event), timers: Seq($timer), call: Seq($call), ended: Bool, cut: Bool};
DocExecute(block, data, event, conf, pending) ==
    CASE block = "datamodel" -> Then([Then([Then([Then([Then([Then([Then([Then([Then([Then([Then([Then([Then([Then([Then([Then([Unchanged([data EXCEPT !.reads = FALSE]) EXCEPT !.ended = FALSE], LAMBDA DocThen1: Unchanged([DocThen1 EXCEPT !.adrift = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen2: Unchanged([DocThen2 EXCEPT !.named = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen3: Unchanged([DocThen3 EXCEPT !.before = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen4: Unchanged([DocThen4 EXCEPT !.proved = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen5: Unchanged([DocThen5 EXCEPT !.here = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen6: Unchanged([DocThen6 EXCEPT !.answers = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen7: Unchanged([DocThen7 EXCEPT !.asks = 0])) EXCEPT !.ended = FALSE], LAMBDA DocThen8: Unchanged([DocThen8 EXCEPT !.last = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen9: Unchanged([DocThen9 EXCEPT !.recent = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen10: Unchanged([DocThen10 EXCEPT !.said = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen11: Unchanged([DocThen11 EXCEPT !.partial = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen12: Unchanged([DocThen12 EXCEPT !.missing = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen13: Unchanged([DocThen13 EXCEPT !.tokens = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen14: Unchanged([DocThen14 EXCEPT !.owed = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen15: Unchanged([DocThen15 EXCEPT !.doubted = FALSE])) EXCEPT !.ended = FALSE], LAMBDA DocThen16: Unchanged([DocThen16 EXCEPT !.due = "none"]))
      [] block = "states.Life.transitions[0]" -> Called(data, Variant("Call_impossible", UNIT))
      [] block = "states.Life.transitions[1]" -> Called(data, Variant("Call_impossible", UNIT))
      [] block = "states.Life.transitions[2]" -> Called(data, Variant("Call_impossible", UNIT))
      [] block = "states.Life.transitions[3]" -> Called(data, Variant("Call_impossible", UNIT))
      [] block = "states.Life.transitions[4]" -> Called(data, Variant("Call_impossible", UNIT))
      [] block = "states.None.transitions[0]" -> Then(Then(Then(Then(Unchanged([data EXCEPT !.named = TRUE]), LAMBDA DocThen17: Unchanged([DocThen17 EXCEPT !.before = FALSE])), LAMBDA DocThen18: Unchanged([DocThen18 EXCEPT !.adrift = FALSE])), LAMBDA DocThen19: Unchanged([DocThen19 EXCEPT !.proved = TRUE])), LAMBDA DocThen20: Raised(DocThen20, Variant("Ev_known_2emet", UNIT)))
      [] block = "states.None.transitions[1]" -> Then(Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = TRUE]), LAMBDA DocThen21: Unchanged([DocThen21 EXCEPT !.before = FALSE])), LAMBDA DocThen22: Unchanged([DocThen22 EXCEPT !.adrift = FALSE])), LAMBDA DocThen23: Unchanged([DocThen23 EXCEPT !.proved = TRUE])), LAMBDA DocThen24: Raised(DocThen24, Variant("Ev_known_2emet", UNIT))), LAMBDA DocThen25: Raised(DocThen25, Variant("Ev_known_2estood", UNIT))), LAMBDA DocThen26: Raised(DocThen26, Variant("Ev_known_2eawaited", UNIT)))
      [] block = "states.None.transitions[2]" -> Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = TRUE]), LAMBDA DocThen27: Unchanged([DocThen27 EXCEPT !.before = FALSE])), LAMBDA DocThen28: Unchanged([DocThen28 EXCEPT !.adrift = FALSE])), LAMBDA DocThen29: Unchanged([DocThen29 EXCEPT !.proved = TRUE])), LAMBDA DocThen30: Raised(DocThen30, Variant("Ev_known_2emet", UNIT))), LAMBDA DocThen31: Raised(DocThen31, Variant("Ev_known_2estood", UNIT)))
      [] block = "states.None.transitions[3]" -> Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = TRUE]), LAMBDA DocThen32: Unchanged([DocThen32 EXCEPT !.before = FALSE])), LAMBDA DocThen33: Unchanged([DocThen33 EXCEPT !.adrift = FALSE])), LAMBDA DocThen34: Unchanged([DocThen34 EXCEPT !.proved = TRUE])), LAMBDA DocThen35: Raised(DocThen35, Variant("Ev_known_2emet", UNIT))), LAMBDA DocThen36: Raised(DocThen36, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.None.transitions[4]" -> Then(Then(Then(Then(Unchanged([data EXCEPT !.named = FALSE]), LAMBDA DocThen37: Unchanged([DocThen37 EXCEPT !.before = FALSE])), LAMBDA DocThen38: Unchanged([DocThen38 EXCEPT !.adrift = FALSE])), LAMBDA DocThen39: Unchanged([DocThen39 EXCEPT !.proved = FALSE])), LAMBDA DocThen40: Raised(DocThen40, Variant("Ev_known_2emet", UNIT)))
      [] block = "states.None.transitions[5]" -> Then(Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = FALSE]), LAMBDA DocThen41: Unchanged([DocThen41 EXCEPT !.before = FALSE])), LAMBDA DocThen42: Unchanged([DocThen42 EXCEPT !.adrift = FALSE])), LAMBDA DocThen43: Unchanged([DocThen43 EXCEPT !.proved = FALSE])), LAMBDA DocThen44: Raised(DocThen44, Variant("Ev_known_2emet", UNIT))), LAMBDA DocThen45: Raised(DocThen45, Variant("Ev_known_2estood", UNIT))), LAMBDA DocThen46: Raised(DocThen46, Variant("Ev_known_2eawaited", UNIT)))
      [] block = "states.None.transitions[6]" -> Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = FALSE]), LAMBDA DocThen47: Unchanged([DocThen47 EXCEPT !.before = FALSE])), LAMBDA DocThen48: Unchanged([DocThen48 EXCEPT !.adrift = FALSE])), LAMBDA DocThen49: Unchanged([DocThen49 EXCEPT !.proved = FALSE])), LAMBDA DocThen50: Raised(DocThen50, Variant("Ev_known_2emet", UNIT))), LAMBDA DocThen51: Raised(DocThen51, Variant("Ev_known_2estood", UNIT)))
      [] block = "states.None.transitions[7]" -> Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = FALSE]), LAMBDA DocThen52: Unchanged([DocThen52 EXCEPT !.before = FALSE])), LAMBDA DocThen53: Unchanged([DocThen53 EXCEPT !.adrift = FALSE])), LAMBDA DocThen54: Unchanged([DocThen54 EXCEPT !.proved = FALSE])), LAMBDA DocThen55: Raised(DocThen55, Variant("Ev_known_2emet", UNIT))), LAMBDA DocThen56: Raised(DocThen56, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Here.transitions[1]" -> Then(Then(Unchanged([data EXCEPT !.before = TRUE]), LAMBDA DocThen57: Unchanged([DocThen57 EXCEPT !.adrift = FALSE])), LAMBDA DocThen58: Raised(DocThen58, Variant("Ev_known_2eother", UNIT)))
      [] block = "states.Here.transitions[2]" -> Then(Then(Then(Unchanged([data EXCEPT !.before = TRUE]), LAMBDA DocThen59: Unchanged([DocThen59 EXCEPT !.adrift = FALSE])), LAMBDA DocThen60: Raised(DocThen60, Variant("Ev_known_2eother", UNIT))), LAMBDA DocThen61: Raised(DocThen61, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Here.transitions[3]" -> Then(Then(Then(Then(Unchanged([data EXCEPT !.named = TRUE]), LAMBDA DocThen62: Unchanged([DocThen62 EXCEPT !.before = FALSE])), LAMBDA DocThen63: Unchanged([DocThen63 EXCEPT !.adrift = FALSE])), LAMBDA DocThen64: Unchanged([DocThen64 EXCEPT !.proved = TRUE])), LAMBDA DocThen65: Raised(DocThen65, Variant("Ev_known_2eunknown", UNIT)))
      [] block = "states.Here.transitions[4]" -> Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = TRUE]), LAMBDA DocThen66: Unchanged([DocThen66 EXCEPT !.before = FALSE])), LAMBDA DocThen67: Unchanged([DocThen67 EXCEPT !.adrift = FALSE])), LAMBDA DocThen68: Unchanged([DocThen68 EXCEPT !.proved = TRUE])), LAMBDA DocThen69: Raised(DocThen69, Variant("Ev_known_2eunknown", UNIT))), LAMBDA DocThen70: Raised(DocThen70, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Here.transitions[5]" -> Raised(data, Variant("Ev_known_2eunproved", UNIT))
      [] block = "states.Here.transitions[6]" -> Then(Raised(data, Variant("Ev_known_2eunproved", UNIT)), LAMBDA DocThen71: Raised(DocThen71, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Here.transitions[7]" -> Then(Then(Then(Then(Unchanged([data EXCEPT !.named = FALSE]), LAMBDA DocThen72: Unchanged([DocThen72 EXCEPT !.before = FALSE])), LAMBDA DocThen73: Unchanged([DocThen73 EXCEPT !.adrift = FALSE])), LAMBDA DocThen74: Unchanged([DocThen74 EXCEPT !.proved = FALSE])), LAMBDA DocThen75: Raised(DocThen75, Variant("Ev_known_2eunknown", UNIT)))
      [] block = "states.Here.transitions[8]" -> Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = FALSE]), LAMBDA DocThen76: Unchanged([DocThen76 EXCEPT !.before = FALSE])), LAMBDA DocThen77: Unchanged([DocThen77 EXCEPT !.adrift = FALSE])), LAMBDA DocThen78: Unchanged([DocThen78 EXCEPT !.proved = FALSE])), LAMBDA DocThen79: Raised(DocThen79, Variant("Ev_known_2eunknown", UNIT))), LAMBDA DocThen80: Raised(DocThen80, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Here.transitions[9]" -> Then(Unchanged([data EXCEPT !.proved = TRUE]), LAMBDA DocThen81: Raised(DocThen81, Variant("Ev_known_2eformer", UNIT)))
      [] block = "states.Here.transitions[10]" -> Then(Then(Unchanged([data EXCEPT !.proved = TRUE]), LAMBDA DocThen82: Raised(DocThen82, Variant("Ev_known_2eformer", UNIT))), LAMBDA DocThen83: Raised(DocThen83, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Here.transitions[11]" -> Then(Then(Unchanged([data EXCEPT !.adrift = FALSE]), LAMBDA DocThen84: Raised(DocThen84, Variant("Ev_known_2ehole", UNIT))), LAMBDA DocThen85: Raised(DocThen85, Variant("Ev_known_2ejoined", UNIT)))
      [] block = "states.Here.transitions[12]" -> Then(Then(Unchanged([data EXCEPT !.adrift = FALSE]), LAMBDA DocThen86: Raised(DocThen86, Variant("Ev_known_2eskipped", UNIT))), LAMBDA DocThen87: Raised(DocThen87, Variant("Ev_known_2ejoined", UNIT)))
      [] block = "states.Here.transitions[13]" -> Raised(data, Variant("Ev_known_2ejoined", UNIT))
      [] block = "states.Here.transitions[14]" -> Then(Unchanged([data EXCEPT !.adrift = TRUE]), LAMBDA DocThen88: Unchanged([DocThen88 EXCEPT !.reads = FALSE]))
      [] block = "states.Here.transitions[15]" -> Unchanged([data EXCEPT !.reads = FALSE])
      [] block = "states.Here.transitions[16]" -> Then(Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen89: Unchanged([DocThen89 EXCEPT !.proved = TRUE])), LAMBDA DocThen90: Raised(DocThen90, Variant("Ev_known_2eformer", UNIT)))
      [] block = "states.Here.transitions[17]" -> Then(Then(Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen91: Unchanged([DocThen91 EXCEPT !.proved = TRUE])), LAMBDA DocThen92: Raised(DocThen92, Variant("Ev_known_2eformer", UNIT))), LAMBDA DocThen93: Raised(DocThen93, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Here.transitions[18]" -> Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen94: Raised(DocThen94, Variant("Ev_known_2eskipped", UNIT)))
      [] block = "states.Here.transitions[19]" -> Then(Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen95: Unchanged([DocThen95 EXCEPT !.proved = TRUE])), LAMBDA DocThen96: Raised(DocThen96, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Here.transitions[20]" -> Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen97: Unchanged([DocThen97 EXCEPT !.proved = TRUE]))
      [] block = "states.Here.transitions[21]" -> Raised(data, Variant("Ev_known_2ehole", UNIT))
      [] block = "states.Here.transitions[22]" -> Raised(data, Variant("Ev_known_2egone", UNIT))
      [] block = "states.Doubt.transitions[1]" -> Then(Then(Unchanged([data EXCEPT !.before = TRUE]), LAMBDA DocThen98: Unchanged([DocThen98 EXCEPT !.adrift = FALSE])), LAMBDA DocThen99: Raised(DocThen99, Variant("Ev_known_2eother", UNIT)))
      [] block = "states.Doubt.transitions[2]" -> Then(Then(Then(Unchanged([data EXCEPT !.before = TRUE]), LAMBDA DocThen100: Unchanged([DocThen100 EXCEPT !.adrift = FALSE])), LAMBDA DocThen101: Raised(DocThen101, Variant("Ev_known_2eother", UNIT))), LAMBDA DocThen102: Raised(DocThen102, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Doubt.transitions[3]" -> Then(Then(Then(Then(Unchanged([data EXCEPT !.named = TRUE]), LAMBDA DocThen103: Unchanged([DocThen103 EXCEPT !.before = FALSE])), LAMBDA DocThen104: Unchanged([DocThen104 EXCEPT !.adrift = FALSE])), LAMBDA DocThen105: Unchanged([DocThen105 EXCEPT !.proved = TRUE])), LAMBDA DocThen106: Raised(DocThen106, Variant("Ev_known_2eunknown", UNIT)))
      [] block = "states.Doubt.transitions[4]" -> Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = TRUE]), LAMBDA DocThen107: Unchanged([DocThen107 EXCEPT !.before = FALSE])), LAMBDA DocThen108: Unchanged([DocThen108 EXCEPT !.adrift = FALSE])), LAMBDA DocThen109: Unchanged([DocThen109 EXCEPT !.proved = TRUE])), LAMBDA DocThen110: Raised(DocThen110, Variant("Ev_known_2eunknown", UNIT))), LAMBDA DocThen111: Raised(DocThen111, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Doubt.transitions[5]" -> Raised(data, Variant("Ev_known_2eunproved", UNIT))
      [] block = "states.Doubt.transitions[6]" -> Then(Raised(data, Variant("Ev_known_2eunproved", UNIT)), LAMBDA DocThen112: Raised(DocThen112, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Doubt.transitions[7]" -> Then(Then(Then(Then(Unchanged([data EXCEPT !.named = FALSE]), LAMBDA DocThen113: Unchanged([DocThen113 EXCEPT !.before = FALSE])), LAMBDA DocThen114: Unchanged([DocThen114 EXCEPT !.adrift = FALSE])), LAMBDA DocThen115: Unchanged([DocThen115 EXCEPT !.proved = FALSE])), LAMBDA DocThen116: Raised(DocThen116, Variant("Ev_known_2eunknown", UNIT)))
      [] block = "states.Doubt.transitions[8]" -> Then(Then(Then(Then(Then(Unchanged([data EXCEPT !.named = FALSE]), LAMBDA DocThen117: Unchanged([DocThen117 EXCEPT !.before = FALSE])), LAMBDA DocThen118: Unchanged([DocThen118 EXCEPT !.adrift = FALSE])), LAMBDA DocThen119: Unchanged([DocThen119 EXCEPT !.proved = FALSE])), LAMBDA DocThen120: Raised(DocThen120, Variant("Ev_known_2eunknown", UNIT))), LAMBDA DocThen121: Raised(DocThen121, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Doubt.transitions[9]" -> Then(Then(Unchanged([data EXCEPT !.proved = TRUE]), LAMBDA DocThen122: Raised(DocThen122, Variant("Ev_known_2eformer", UNIT))), LAMBDA DocThen123: Raised(DocThen123, Variant("Ev_known_2eback", UNIT)))
      [] block = "states.Doubt.transitions[10]" -> Then(Then(Then(Unchanged([data EXCEPT !.proved = TRUE]), LAMBDA DocThen124: Raised(DocThen124, Variant("Ev_known_2eformer", UNIT))), LAMBDA DocThen125: Raised(DocThen125, Variant("Ev_known_2eback", UNIT))), LAMBDA DocThen126: Raised(DocThen126, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Doubt.transitions[11]" -> Then(Then(Then(Unchanged([data EXCEPT !.adrift = FALSE]), LAMBDA DocThen127: Raised(DocThen127, Variant("Ev_known_2eback", UNIT))), LAMBDA DocThen128: Raised(DocThen128, Variant("Ev_known_2ehole", UNIT))), LAMBDA DocThen129: Raised(DocThen129, Variant("Ev_known_2ejoined", UNIT)))
      [] block = "states.Doubt.transitions[12]" -> Then(Then(Then(Unchanged([data EXCEPT !.adrift = FALSE]), LAMBDA DocThen130: Raised(DocThen130, Variant("Ev_known_2eback", UNIT))), LAMBDA DocThen131: Raised(DocThen131, Variant("Ev_known_2eskipped", UNIT))), LAMBDA DocThen132: Raised(DocThen132, Variant("Ev_known_2ejoined", UNIT)))
      [] block = "states.Doubt.transitions[13]" -> Then(Raised(data, Variant("Ev_known_2eback", UNIT)), LAMBDA DocThen133: Raised(DocThen133, Variant("Ev_known_2ejoined", UNIT)))
      [] block = "states.Doubt.transitions[14]" -> Then(Unchanged([data EXCEPT !.adrift = TRUE]), LAMBDA DocThen134: Unchanged([DocThen134 EXCEPT !.reads = FALSE]))
      [] block = "states.Doubt.transitions[15]" -> Unchanged([data EXCEPT !.reads = FALSE])
      [] block = "states.Doubt.transitions[16]" -> Then(Then(Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen135: Unchanged([DocThen135 EXCEPT !.proved = TRUE])), LAMBDA DocThen136: Raised(DocThen136, Variant("Ev_known_2eformer", UNIT))), LAMBDA DocThen137: Raised(DocThen137, Variant("Ev_known_2eback", UNIT)))
      [] block = "states.Doubt.transitions[17]" -> Then(Then(Then(Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen138: Unchanged([DocThen138 EXCEPT !.proved = TRUE])), LAMBDA DocThen139: Raised(DocThen139, Variant("Ev_known_2eformer", UNIT))), LAMBDA DocThen140: Raised(DocThen140, Variant("Ev_known_2eback", UNIT))), LAMBDA DocThen141: Raised(DocThen141, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Doubt.transitions[18]" -> Then(Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen142: Raised(DocThen142, Variant("Ev_known_2eback", UNIT))), LAMBDA DocThen143: Raised(DocThen143, Variant("Ev_known_2eskipped", UNIT)))
      [] block = "states.Doubt.transitions[19]" -> Then(Then(Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen144: Unchanged([DocThen144 EXCEPT !.proved = TRUE])), LAMBDA DocThen145: Raised(DocThen145, Variant("Ev_known_2eback", UNIT))), LAMBDA DocThen146: Raised(DocThen146, Variant("Ev_known_2ehole", UNIT)))
      [] block = "states.Doubt.transitions[20]" -> Then(Then(Unchanged([data EXCEPT !.reads = TRUE]), LAMBDA DocThen147: Unchanged([DocThen147 EXCEPT !.proved = TRUE])), LAMBDA DocThen148: Raised(DocThen148, Variant("Ev_known_2eback", UNIT)))
      [] block = "states.Doubt.transitions[22]" -> Raised(data, Variant("Ev_known_2egone", UNIT))
      [] block = "states.Doubt.transitions[23]" -> Raised(data, Variant("Ev_known_2egone", UNIT))
      [] block = "states.Knowledge.transitions[0]" -> Then(Called(data, Variant("Call_tell__held", UNIT)), LAMBDA DocThen149: Unchanged([DocThen149 EXCEPT !.missing = TRUE]))
      [] block = "states.Knowledge.transitions[1]" -> Unchanged([data EXCEPT !.answers = data.named])
      [] block = "states.Knowledge.transitions[2]" -> Unchanged([data EXCEPT !.partial = TRUE])
      [] block = "states.Knowledge.transitions[3]" -> Unchanged([data EXCEPT !.tokens = TRUE])
      [] block = "states.Knowledge.transitions[4]" -> Then(Then(Then(Then(Then(Then(Then(Then(Then(Called(data, Variant("Call_doubt__life", UNIT)), LAMBDA DocThen150: Unchanged([DocThen150 EXCEPT !.answers = DocThen150.named])), LAMBDA DocThen151: Unchanged([DocThen151 EXCEPT !.asks = 0])), LAMBDA DocThen152: Unchanged([DocThen152 EXCEPT !.last = FALSE])), LAMBDA DocThen153: Unchanged([DocThen153 EXCEPT !.recent = FALSE])), LAMBDA DocThen154: Unchanged([DocThen154 EXCEPT !.partial = FALSE])), LAMBDA DocThen155: Unchanged([DocThen155 EXCEPT !.missing = FALSE])), LAMBDA DocThen156: Unchanged([DocThen156 EXCEPT !.tokens = FALSE])), LAMBDA DocThen157: Unchanged([DocThen157 EXCEPT !.owed = FALSE])), LAMBDA DocThen158: Unchanged([DocThen158 EXCEPT !.doubted = TRUE]))
      [] block = "states.Knowledge.transitions[5]" -> Then(Then(Then(Then(Then(Then(Then(Then(Then(Called(data, Variant("Call_doubt__life__again", UNIT)), LAMBDA DocThen159: Unchanged([DocThen159 EXCEPT !.answers = DocThen159.named])), LAMBDA DocThen160: Unchanged([DocThen160 EXCEPT !.asks = 0])), LAMBDA DocThen161: Unchanged([DocThen161 EXCEPT !.last = FALSE])), LAMBDA DocThen162: Unchanged([DocThen162 EXCEPT !.recent = FALSE])), LAMBDA DocThen163: Unchanged([DocThen163 EXCEPT !.partial = FALSE])), LAMBDA DocThen164: Unchanged([DocThen164 EXCEPT !.missing = FALSE])), LAMBDA DocThen165: Unchanged([DocThen165 EXCEPT !.tokens = FALSE])), LAMBDA DocThen166: Unchanged([DocThen166 EXCEPT !.owed = FALSE])), LAMBDA DocThen167: Unchanged([DocThen167 EXCEPT !.doubted = TRUE]))
      [] block = "states.Knowledge.transitions[6]" -> Then(Then(Then(Then(Then(Then(Then(Then(Called(data, Variant("Call_end__life", UNIT)), LAMBDA DocThen168: Unchanged([DocThen168 EXCEPT !.answers = TRUE])), LAMBDA DocThen169: Unchanged([DocThen169 EXCEPT !.asks = 0])), LAMBDA DocThen170: Unchanged([DocThen170 EXCEPT !.last = FALSE])), LAMBDA DocThen171: Unchanged([DocThen171 EXCEPT !.recent = FALSE])), LAMBDA DocThen172: Unchanged([DocThen172 EXCEPT !.partial = FALSE])), LAMBDA DocThen173: Unchanged([DocThen173 EXCEPT !.missing = TRUE])), LAMBDA DocThen174: Unchanged([DocThen174 EXCEPT !.owed = FALSE])), LAMBDA DocThen175: Unchanged([DocThen175 EXCEPT !.doubted = FALSE]))
      [] block = "states.Knowledge.transitions[7]" -> Then(Then(Then(Then(Then(Then(Then(Then(Called(data, Variant("Call_end__life", UNIT)), LAMBDA DocThen176: Unchanged([DocThen176 EXCEPT !.answers = TRUE])), LAMBDA DocThen177: Unchanged([DocThen177 EXCEPT !.asks = 0])), LAMBDA DocThen178: Unchanged([DocThen178 EXCEPT !.last = FALSE])), LAMBDA DocThen179: Unchanged([DocThen179 EXCEPT !.partial = FALSE])), LAMBDA DocThen180: Unchanged([DocThen180 EXCEPT !.missing = FALSE])), LAMBDA DocThen181: Unchanged([DocThen181 EXCEPT !.tokens = FALSE])), LAMBDA DocThen182: Unchanged([DocThen182 EXCEPT !.owed = FALSE])), LAMBDA DocThen183: Unchanged([DocThen183 EXCEPT !.doubted = FALSE]))
      [] block = "states.Knowledge.transitions[8]" -> Called(data, Variant("Call_keep__former", UNIT))
      [] block = "states.Knowledge.transitions[9]" -> Then(Called(data, Variant("Call_lines__unsure", UNIT)), LAMBDA DocThen184: Unchanged([DocThen184 EXCEPT !.missing = TRUE]))
      [] block = "states.Knowledge.transitions[11]" -> Then(Called(data, Variant("Call_settle__lines", UNIT)), LAMBDA DocThen185: Unchanged([DocThen185 EXCEPT !.recent = FALSE]))
      [] block = "states.Knowledge.transitions[13]" -> Then(Then(Then(Then(Then(Then(Then(Then(Then(Then(Called(data, Variant("Call_drop__lines", UNIT)), LAMBDA DocThen186: Unchanged([DocThen186 EXCEPT !.answers = FALSE])), LAMBDA DocThen187: Unchanged([DocThen187 EXCEPT !.asks = 0])), LAMBDA DocThen188: Unchanged([DocThen188 EXCEPT !.last = FALSE])), LAMBDA DocThen189: Unchanged([DocThen189 EXCEPT !.recent = FALSE])), LAMBDA DocThen190: Unchanged([DocThen190 EXCEPT !.said = FALSE])), LAMBDA DocThen191: Unchanged([DocThen191 EXCEPT !.partial = FALSE])), LAMBDA DocThen192: Unchanged([DocThen192 EXCEPT !.missing = FALSE])), LAMBDA DocThen193: Unchanged([DocThen193 EXCEPT !.tokens = FALSE])), LAMBDA DocThen194: Unchanged([DocThen194 EXCEPT !.owed = FALSE])), LAMBDA DocThen195: Unchanged([DocThen195 EXCEPT !.doubted = FALSE]))
      [] block = "states.Knowledge.transitions[14]" -> Then(Then(Then(Called(data, Variant("Call_stand__old", UNIT)), LAMBDA DocThen196: Unchanged([DocThen196 EXCEPT !.answers = TRUE])), LAMBDA DocThen197: Unchanged([DocThen197 EXCEPT !.recent = DocThen197.named])), LAMBDA DocThen198: Unchanged([DocThen198 EXCEPT !.said = TRUE]))
      [] block = "states.Knowledge.transitions[15]" -> Then(Then(Then(Called(data, Variant("Call_stand__line", UNIT)), LAMBDA DocThen199: Unchanged([DocThen199 EXCEPT !.answers = TRUE])), LAMBDA DocThen200: Unchanged([DocThen200 EXCEPT !.recent = DocThen200.named])), LAMBDA DocThen201: Unchanged([DocThen201 EXCEPT !.said = TRUE]))
      [] block = "states.Knowledge.transitions[16]" -> Then(Called(data, Variant("Call_stand__old", UNIT)), LAMBDA DocThen202: Unchanged([DocThen202 EXCEPT !.said = TRUE]))
      [] block = "states.Knowledge.transitions[17]" -> Then(Called(data, Variant("Call_stand__line", UNIT)), LAMBDA DocThen203: Unchanged([DocThen203 EXCEPT !.said = TRUE]))
      [] block = "states.Knowledge.transitions[18]" -> Called(data, Variant("Call_end__line", UNIT))
      [] block = "states.Knowledge.transitions[19]" -> Then(Called(data, Variant("Call_lines__unsure", UNIT)), LAMBDA DocThen204: Unchanged([DocThen204 EXCEPT !.missing = TRUE]))
      [] block = "states.Knowledge.transitions[20]" -> Unchanged([data EXCEPT !.owed = FALSE])
      [] block = "states.Knowledge.transitions[22]" -> Called(data, Variant("Call_sweep__former", UNIT))
      [] block = "states.Knowledge.transitions[28]" -> Unchanged([data EXCEPT !.owed = TRUE])
      [] block = "states.Right.transitions[0]" -> Called(data, Variant("Call_tell__held", UNIT))
      [] block = "states.Right.transitions[1]" -> Then(Called(data, Variant("Call_keep__former", UNIT)), LAMBDA DocThen205: Unchanged([DocThen205 EXCEPT !.missing = TRUE]))
      [] block = "states.Right.transitions[2]" -> Unchanged([data EXCEPT !.missing = TRUE])
      [] block = "states.Right.transitions[3]" -> Called(data, Variant("Call_sweep__rest", UNIT))
      [] block = "states.Right.transitions[4]" -> Called(data, Variant("Call_sweep__asked", UNIT))
      [] block = "states.Right.transitions[6]" -> Unchanged([data EXCEPT !.owed = TRUE])
      [] block = "states.Awaited.transitions[1]" -> Then(Unchanged([data EXCEPT !.asks = 0]), LAMBDA DocThen206: Unchanged([DocThen206 EXCEPT !.owed = FALSE]))
      [] block = "states.ToAsk.transitions[0]" -> Then(Then(Called(data, Variant("Call_say__ask", UNIT)), LAMBDA DocThen207: Computed(DocThen207, WrappingAdd("uint8", DocThen207.asks, 1), LAMBDA DocGot208: Unchanged([DocThen207 EXCEPT !.asks = DocGot208]), <<>>)), LAMBDA DocThen209: Unchanged([DocThen209 EXCEPT !.last = FALSE]))
      [] block = "states.ToAsk.transitions[1]" -> Unchanged([data EXCEPT !.asks = 0])
      [] block = "states.Waiting.transitions[2]" -> Then(Then(Called(data, Variant("Call_sweep__rest", UNIT)), LAMBDA DocThen210: Unchanged([DocThen210 EXCEPT !.partial = TRUE])), LAMBDA DocThen211: Unchanged([DocThen211 EXCEPT !.last = FALSE]))
      [] block = "states.Waiting.transitions[3]" -> Then(Then(Then(Called(data, Variant("Call_sweep__rest", UNIT)), LAMBDA DocThen212: Unchanged([DocThen212 EXCEPT !.partial = TRUE])), LAMBDA DocThen213: Unchanged([DocThen213 EXCEPT !.asks = 0])), LAMBDA DocThen214: Unchanged([DocThen214 EXCEPT !.last = FALSE]))
      [] block = "states.Waiting.transitions[4]" -> Called(data, Variant("Call_sweep__rest", UNIT))
      [] block = "states.Waiting.transitions[5]" -> Then(Then(Then(Then(Then(Then(Then(Then(Called(data, Variant("Call_sweep__asked", UNIT)), LAMBDA DocThen215: Unchanged([DocThen215 EXCEPT !.answers = TRUE])), LAMBDA DocThen216: Unchanged([DocThen216 EXCEPT !.partial = FALSE])), LAMBDA DocThen217: Unchanged([DocThen217 EXCEPT !.missing = FALSE])), LAMBDA DocThen218: Unchanged([DocThen218 EXCEPT !.tokens = FALSE])), LAMBDA DocThen219: Unchanged([DocThen219 EXCEPT !.owed = FALSE])), LAMBDA DocThen220: Unchanged([DocThen220 EXCEPT !.doubted = FALSE])), LAMBDA DocThen221: Unchanged([DocThen221 EXCEPT !.asks = 0])), LAMBDA DocThen222: Unchanged([DocThen222 EXCEPT !.last = FALSE]))
      [] block = "states.Waiting.transitions[6]" -> Unchanged([data EXCEPT !.last = TRUE])
      [] block = "states.Waiting.transitions[7]" -> Unchanged([data EXCEPT !.last = FALSE])
      [] block = "states.Waiting.transitions[8]" -> Unchanged([data EXCEPT !.last = FALSE])
      [] block = "states.NoWay.transitions[0]" -> Then(Called(data, Variant("Call_sweep__rest", UNIT)), LAMBDA DocThen223: Unchanged([DocThen223 EXCEPT !.partial = TRUE]))
      [] block = "states.NoWay.transitions[1]" -> Then(Then(Called(data, Variant("Call_sweep__rest", UNIT)), LAMBDA DocThen224: Unchanged([DocThen224 EXCEPT !.partial = TRUE])), LAMBDA DocThen225: Unchanged([DocThen225 EXCEPT !.asks = 0]))
      [] block = "states.NoWay.transitions[2]" -> Called(data, Variant("Call_sweep__rest", UNIT))
      [] block = "states.NoWay.transitions[3]" -> Then(Then(Then(Then(Then(Then(Then(Then(Called(data, Variant("Call_sweep__asked", UNIT)), LAMBDA DocThen226: Unchanged([DocThen226 EXCEPT !.answers = TRUE])), LAMBDA DocThen227: Unchanged([DocThen227 EXCEPT !.partial = FALSE])), LAMBDA DocThen228: Unchanged([DocThen228 EXCEPT !.missing = FALSE])), LAMBDA DocThen229: Unchanged([DocThen229 EXCEPT !.tokens = FALSE])), LAMBDA DocThen230: Unchanged([DocThen230 EXCEPT !.owed = FALSE])), LAMBDA DocThen231: Unchanged([DocThen231 EXCEPT !.doubted = FALSE])), LAMBDA DocThen232: Unchanged([DocThen232 EXCEPT !.asks = 0])), LAMBDA DocThen233: Unchanged([DocThen233 EXCEPT !.last = FALSE]))
      [] block = "states.NoWay.transitions[4]" -> Then(Unchanged([data EXCEPT !.asks = 0]), LAMBDA DocThen234: Unchanged([DocThen234 EXCEPT !.due = "none"]))
      [] block = "states.NoWay.transitions[6]" -> Unchanged([data EXCEPT !.owed = TRUE])
      [] block = "onentry Here" -> Then(Unchanged([data EXCEPT !.here = TRUE]), LAMBDA DocThen235: Called(DocThen235, Variant("Call_came", UNIT)))
      [] block = "onentry Right" -> Unchanged([data EXCEPT !.due = "none"])
      [] block = "onentry Awaited" -> Then(Then(Unchanged([data EXCEPT !.asks = 1]), LAMBDA DocThen236: Branched(DocThen236, Ok(DocThen236.here), LAMBDA DocThen237: Unchanged([DocThen237 EXCEPT !.due = "window"]), LAMBDA DocThen238: Unchanged([DocThen238 EXCEPT !.due = "none"]), <<>>)), LAMBDA DocThen239: Called(DocThen239, Variant("Call_await__end", UNIT)))
      [] block = "onentry ToAsk" -> Then(Branched(data, Ok((data.missing \/ data.owed)), LAMBDA DocThen240: Unchanged([DocThen240 EXCEPT !.tokens = TRUE]), LAMBDA DocThen241: Unchanged(DocThen241), <<>>), LAMBDA DocThen242: Branched(DocThen242, Ok((~DocThen242.here)), LAMBDA DocThen243: Unchanged([DocThen243 EXCEPT !.due = "none"]), LAMBDA DocThen244: Branched(DocThen244, Ok((DocThen244.asks < 4)), LAMBDA DocThen245: Unchanged([DocThen245 EXCEPT !.due = "ask"]), LAMBDA DocThen246: Unchanged([DocThen246 EXCEPT !.due = "beat"]), <<>>), <<>>))
      [] block = "onentry Waiting" -> Unchanged([data EXCEPT !.due = "window"])
      [] block = "onentry NoWay" -> Unchanged([data EXCEPT !.due = "beat"])
      [] block = "onexit Here" -> Then(Then(Unchanged([data EXCEPT !.here = FALSE]), LAMBDA DocThen247: Unchanged([DocThen247 EXCEPT !.due = "none"])), LAMBDA DocThen248: Called(DocThen248, Variant("Call_went", UNIT)))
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
     s1 |-> DocNoEvent,
     s2 |-> DocNoEvent,
     s3 |-> DocNoEvent]

\* The events of q, then those of s (AppendixD.tla's \o), with over where
\* they are more than the capacity.
\* @type: ($fqueue, Seq($event)) => $fqueue;
QueueCat(q, s) ==
    [len |-> q.len + Len(s),
     over |-> q.over \/ q.len + Len(s) > QueueCapacity,
     s1 |-> IF 1 <= q.len THEN q.s1 ELSE IF 1 - q.len <= Len(s) THEN s[1 - q.len] ELSE DocNoEvent,
     s2 |-> IF 2 <= q.len THEN q.s2 ELSE IF 2 - q.len <= Len(s) THEN s[2 - q.len] ELSE DocNoEvent,
     s3 |-> IF 3 <= q.len THEN q.s3 ELSE IF 3 - q.len <= Len(s) THEN s[3 - q.len] ELSE DocNoEvent]

\* The events of q but its first (AppendixD.tla's Tail).
\* @type: $fqueue => $fqueue;
QueueTail(q) ==
    [len |-> q.len - 1,
     over |-> q.over,
     s1 |-> q.s2,
     s2 |-> q.s3,
     s3 |-> DocNoEvent]

\* The events q holds, as the sequence AppendixD.tla holds.
\* @type: $fqueue => Seq($event);
QueueSeq(q) == SubSeq(<<q.s1, q.s2,
                        q.s3>>, 1, IF q.len > QueueCapacity THEN QueueCapacity ELSE q.len)

\* The queue of no event.
\* @type: $fdelayed;
DelayedEmpty ==
    [len |-> 0,
     over |-> FALSE,
     s1 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s2 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s3 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s4 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s5 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s6 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s7 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s8 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s9 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s10 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s11 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s12 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s13 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s14 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s15 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s16 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s17 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s18 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s19 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s20 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s21 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s22 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s23 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s24 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s25 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s26 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s27 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s28 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s29 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s30 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s31 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s32 |-> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>]]

\* The sends s in the slots of q, with over where q was or where the most
\* held at once while they were made, peak, are more than the capacity
\* (Effects.tla's Timed and TimedPeak).
\* @type: ($fdelayed, Seq($pending), Int) => $fdelayed;
DelayedOf(q, s, peak) ==
    [len |-> Len(s),
     over |-> q.over \/ peak > DelayedCapacity,
     s1 |-> IF 1 <= Len(s) THEN s[1] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s2 |-> IF 2 <= Len(s) THEN s[2] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s3 |-> IF 3 <= Len(s) THEN s[3] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s4 |-> IF 4 <= Len(s) THEN s[4] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s5 |-> IF 5 <= Len(s) THEN s[5] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s6 |-> IF 6 <= Len(s) THEN s[6] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s7 |-> IF 7 <= Len(s) THEN s[7] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s8 |-> IF 8 <= Len(s) THEN s[8] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s9 |-> IF 9 <= Len(s) THEN s[9] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s10 |-> IF 10 <= Len(s) THEN s[10] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s11 |-> IF 11 <= Len(s) THEN s[11] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s12 |-> IF 12 <= Len(s) THEN s[12] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s13 |-> IF 13 <= Len(s) THEN s[13] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s14 |-> IF 14 <= Len(s) THEN s[14] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s15 |-> IF 15 <= Len(s) THEN s[15] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s16 |-> IF 16 <= Len(s) THEN s[16] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s17 |-> IF 17 <= Len(s) THEN s[17] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s18 |-> IF 18 <= Len(s) THEN s[18] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s19 |-> IF 19 <= Len(s) THEN s[19] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s20 |-> IF 20 <= Len(s) THEN s[20] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s21 |-> IF 21 <= Len(s) THEN s[21] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s22 |-> IF 22 <= Len(s) THEN s[22] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s23 |-> IF 23 <= Len(s) THEN s[23] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s24 |-> IF 24 <= Len(s) THEN s[24] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s25 |-> IF 25 <= Len(s) THEN s[25] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s26 |-> IF 26 <= Len(s) THEN s[26] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s27 |-> IF 27 <= Len(s) THEN s[27] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s28 |-> IF 28 <= Len(s) THEN s[28] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s29 |-> IF 29 <= Len(s) THEN s[29] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s30 |-> IF 30 <= Len(s) THEN s[30] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s31 |-> IF 31 <= Len(s) THEN s[31] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>],
     s32 |-> IF 32 <= Len(s) THEN s[32] ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>]]

\* The event at the place i of q.
\* @type: ($fdelayed, Int) => $pending;
DelayedAt(q, i) ==
    CASE i = 1 -> q.s1
      [] i = 2 -> q.s2
      [] i = 3 -> q.s3
      [] i = 4 -> q.s4
      [] i = 5 -> q.s5
      [] i = 6 -> q.s6
      [] i = 7 -> q.s7
      [] i = 8 -> q.s8
      [] i = 9 -> q.s9
      [] i = 10 -> q.s10
      [] i = 11 -> q.s11
      [] i = 12 -> q.s12
      [] i = 13 -> q.s13
      [] i = 14 -> q.s14
      [] i = 15 -> q.s15
      [] i = 16 -> q.s16
      [] i = 17 -> q.s17
      [] i = 18 -> q.s18
      [] i = 19 -> q.s19
      [] i = 20 -> q.s20
      [] i = 21 -> q.s21
      [] i = 22 -> q.s22
      [] i = 23 -> q.s23
      [] i = 24 -> q.s24
      [] i = 25 -> q.s25
      [] i = 26 -> q.s26
      [] i = 27 -> q.s27
      [] i = 28 -> q.s28
      [] i = 29 -> q.s29
      [] i = 30 -> q.s30
      [] i = 31 -> q.s31
      [] i = 32 -> q.s32
      [] OTHER -> [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>]

\* The events of q but the one at the place i.
\* @type: ($fdelayed, Int) => $fdelayed;
DelayedRemove(q, i) ==
    [len |-> q.len - 1,
     over |-> q.over,
     s1 |-> IF 1 < i THEN q.s1 ELSE q.s2,
     s2 |-> IF 2 < i THEN q.s2 ELSE q.s3,
     s3 |-> IF 3 < i THEN q.s3 ELSE q.s4,
     s4 |-> IF 4 < i THEN q.s4 ELSE q.s5,
     s5 |-> IF 5 < i THEN q.s5 ELSE q.s6,
     s6 |-> IF 6 < i THEN q.s6 ELSE q.s7,
     s7 |-> IF 7 < i THEN q.s7 ELSE q.s8,
     s8 |-> IF 8 < i THEN q.s8 ELSE q.s9,
     s9 |-> IF 9 < i THEN q.s9 ELSE q.s10,
     s10 |-> IF 10 < i THEN q.s10 ELSE q.s11,
     s11 |-> IF 11 < i THEN q.s11 ELSE q.s12,
     s12 |-> IF 12 < i THEN q.s12 ELSE q.s13,
     s13 |-> IF 13 < i THEN q.s13 ELSE q.s14,
     s14 |-> IF 14 < i THEN q.s14 ELSE q.s15,
     s15 |-> IF 15 < i THEN q.s15 ELSE q.s16,
     s16 |-> IF 16 < i THEN q.s16 ELSE q.s17,
     s17 |-> IF 17 < i THEN q.s17 ELSE q.s18,
     s18 |-> IF 18 < i THEN q.s18 ELSE q.s19,
     s19 |-> IF 19 < i THEN q.s19 ELSE q.s20,
     s20 |-> IF 20 < i THEN q.s20 ELSE q.s21,
     s21 |-> IF 21 < i THEN q.s21 ELSE q.s22,
     s22 |-> IF 22 < i THEN q.s22 ELSE q.s23,
     s23 |-> IF 23 < i THEN q.s23 ELSE q.s24,
     s24 |-> IF 24 < i THEN q.s24 ELSE q.s25,
     s25 |-> IF 25 < i THEN q.s25 ELSE q.s26,
     s26 |-> IF 26 < i THEN q.s26 ELSE q.s27,
     s27 |-> IF 27 < i THEN q.s27 ELSE q.s28,
     s28 |-> IF 28 < i THEN q.s28 ELSE q.s29,
     s29 |-> IF 29 < i THEN q.s29 ELSE q.s30,
     s30 |-> IF 30 < i THEN q.s30 ELSE q.s31,
     s31 |-> IF 31 < i THEN q.s31 ELSE q.s32,
     s32 |-> IF 32 < i THEN q.s32 ELSE [event |-> DocNoEvent, id |-> Absent, mark |-> 0, internal |-> FALSE, out |-> <<>>]]

\* The events q holds, as the sequence AppendixD.tla holds.
\* @type: $fdelayed => Seq($pending);
DelayedSeq(q) == SubSeq(<<q.s1, q.s2, q.s3, q.s4, q.s5, q.s6, q.s7, q.s8, q.s9,
                          q.s10, q.s11, q.s12, q.s13, q.s14, q.s15, q.s16,
                          q.s17, q.s18, q.s19, q.s20, q.s21, q.s22, q.s23,
                          q.s24, q.s25, q.s26, q.s27, q.s28, q.s29, q.s30,
                          q.s31,
                          q.s32>>, 1, IF q.len > DelayedCapacity THEN DelayedCapacity ELSE q.len)

\* No queue was ever given more events than its capacity: past it a queue
\* is no longer AppendixD.tla's, so a run that reaches it is a violation,
\* never an event dropped.
\* @type: Bool;
NoOverflow == ~internalQueue.over /\ ~externalQueue.over /\ ~delayed.over

\* The rows written in each state, in document order (AppendixD.tla's
\* TransitionsOf), which a trace names a row by.
\* @type: Str => Seq(Int);
TransitionsOf(s) ==
    CASE s = "Life" -> <<1, 2, 3, 4, 5>>
      [] s = "None" -> <<6, 7, 8, 9, 10, 11, 12, 13>>
      [] s = "Here" -> <<14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37>>
      [] s = "Doubt" -> <<38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61>>
      [] s = "Knowledge" -> <<62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 90, 91>>
      [] s = "Right" -> <<92, 93, 94, 95, 96, 97, 98, 99>>
      [] s = "Awaited" -> <<100, 101, 102>>
      [] s = "ToAsk" -> <<103, 104>>
      [] s = "Waiting" -> <<105, 106, 107, 108, 109, 110, 111, 112, 113>>
      [] s = "NoWay" -> <<114, 115, 116, 117, 118, 119, 120>>
      [] OTHER -> <<>>

\* Each state and a proper ancestor of it (AppendixD.tla's IsDescendant).
\* @type: Set(<<Str, Str>>);
DescendantPairs == {<<"Life", "Member">>,
                    <<"None", "Member">>,
                    <<"None", "Life">>,
                    <<"Here", "Member">>,
                    <<"Here", "Life">>,
                    <<"Doubt", "Member">>,
                    <<"Doubt", "Life">>,
                    <<"Knowledge", "Member">>,
                    <<"Right", "Member">>,
                    <<"Right", "Knowledge">>,
                    <<"Awaited", "Member">>,
                    <<"Awaited", "Knowledge">>,
                    <<"ToAsk", "Member">>,
                    <<"ToAsk", "Knowledge">>,
                    <<"Waiting", "Member">>,
                    <<"Waiting", "Knowledge">>,
                    <<"NoWay", "Member">>,
                    <<"NoWay", "Knowledge">>}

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
    [pick |-> <<0, 0, 0, 0, 0, 0, 0, 0>>, raise |-> <<>>, cut |-> FALSE]

\* AppendixD.tla's SelectTransitions.
\* @type: ($event, $fmachine) => $fselection;
SelectTransitions(e, m) ==
    LET ev_c6 == DocGuard("_event.data.life === Verdict.unknown_named && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c7 == DocGuard("_event.data.life === Verdict.unknown_named && _event.data.stood && _event.data.awaited on node.join", m.data, m.event, m.conf)
        ev_c8 == DocGuard("_event.data.life === Verdict.unknown_named && _event.data.stood on node.join", m.data, m.event, m.conf)
        ev_c9 == DocGuard("_event.data.life === Verdict.unknown_named on node.join", m.data, m.event, m.conf)
        ev_c10 == DocGuard("_event.data.first on node.join", m.data, m.event, m.conf)
        ev_c11 == DocGuard("_event.data.stood && _event.data.awaited on node.join", m.data, m.event, m.conf)
        ev_c12 == DocGuard("_event.data.stood on node.join", m.data, m.event, m.conf)
        ev_c14 == DocGuard("_event.data.life === Verdict.before on node.join", m.data, m.event, m.conf)
        ev_c15 == DocGuard("_event.data.life === Verdict.other && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c16 == DocGuard("_event.data.life === Verdict.other on node.join", m.data, m.event, m.conf)
        ev_c17 == DocGuard("_event.data.life === Verdict.unknown_named && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c18 == DocGuard("_event.data.life === Verdict.unknown_named on node.join", m.data, m.event, m.conf)
        ev_c19 == DocGuard("!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c20 == DocGuard("!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join", m.data, m.event, m.conf)
        ev_c21 == DocGuard("_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c22 == DocGuard("_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join", m.data, m.event, m.conf)
        ev_c23 == DocGuard("_event.data.life !== Verdict.same && _event.data.was === Verdict.same on node.join", m.data, m.event, m.conf)
        ev_c24 == DocGuard("_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.join", m.data, m.event, m.conf)
        ev_c25 == DocGuard("_event.data.life === Verdict.same_missed on node.join", m.data, m.event, m.conf)
        ev_c26 == DocGuard("adrift || _event.data.life === Verdict.same_skipped on node.join", m.data, m.event, m.conf)
        ev_c28 == DocGuard("named && before && (adrift || _event.data.life !== Verdict.same) on node.frame", m.data, m.event, m.conf)
        ev_c29 == DocGuard("_event.data.life === Verdict.unknown && (named || _event.data.was === Verdict.unknown) on node.frame", m.data, m.event, m.conf)
        ev_c30 == DocGuard("_event.data.life !== Verdict.same && _event.data.was === Verdict.same on node.frame", m.data, m.event, m.conf)
        ev_c31 == DocGuard("_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.frame", m.data, m.event, m.conf)
        ev_c32 == DocGuard("named && _event.data.life === Verdict.same_missed on node.frame", m.data, m.event, m.conf)
        ev_c33 == DocGuard("_event.data.life === Verdict.same_missed on node.frame", m.data, m.event, m.conf)
        ev_c38 == DocGuard("_event.data.life === Verdict.before on node.join", m.data, m.event, m.conf)
        ev_c39 == DocGuard("_event.data.life === Verdict.other && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c40 == DocGuard("_event.data.life === Verdict.other on node.join", m.data, m.event, m.conf)
        ev_c41 == DocGuard("_event.data.life === Verdict.unknown_named && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c42 == DocGuard("_event.data.life === Verdict.unknown_named on node.join", m.data, m.event, m.conf)
        ev_c43 == DocGuard("!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c44 == DocGuard("!proved && _event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join", m.data, m.event, m.conf)
        ev_c45 == DocGuard("_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown && _event.data.first on node.join", m.data, m.event, m.conf)
        ev_c46 == DocGuard("_event.data.life === Verdict.unknown && _event.data.was === Verdict.unknown on node.join", m.data, m.event, m.conf)
        ev_c47 == DocGuard("_event.data.life !== Verdict.same && _event.data.was === Verdict.same && !_event.data.far on node.join", m.data, m.event, m.conf)
        ev_c48 == DocGuard("_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.join", m.data, m.event, m.conf)
        ev_c49 == DocGuard("_event.data.far || _event.data.life === Verdict.same_missed on node.join", m.data, m.event, m.conf)
        ev_c50 == DocGuard("adrift || _event.data.life === Verdict.same_skipped on node.join", m.data, m.event, m.conf)
        ev_c52 == DocGuard("named && before && (adrift || _event.data.life !== Verdict.same) on node.frame", m.data, m.event, m.conf)
        ev_c53 == DocGuard("_event.data.life === Verdict.unknown && (named || _event.data.was === Verdict.unknown) on node.frame", m.data, m.event, m.conf)
        ev_c54 == DocGuard("_event.data.life !== Verdict.same && _event.data.was === Verdict.same && !_event.data.far on node.frame", m.data, m.event, m.conf)
        ev_c55 == DocGuard("_event.data.life !== Verdict.same && _event.data.was !== Verdict.unknown on node.frame", m.data, m.event, m.conf)
        ev_c56 == DocGuard("named && !_event.data.far && _event.data.life === Verdict.same_missed on node.frame", m.data, m.event, m.conf)
        ev_c57 == DocGuard("_event.data.far || _event.data.life === Verdict.same_missed on node.frame", m.data, m.event, m.conf)
        ev_c68 == DocGuard("recent", m.data, m.event, m.conf)
        ev_c73 == DocGuard("recent", m.data, m.event, m.conf)
        ev_c76 == DocGuard("(answers || _event.data.ours) && _event.data.asked && partial && !missing on word.token", m.data, m.event, m.conf)
        ev_c77 == DocGuard("answers || _event.data.ours on word.token", m.data, m.event, m.conf)
        ev_c78 == DocGuard("_event.data.asked && partial && !missing on word.token", m.data, m.event, m.conf)
        ev_c80 == DocGuard("_event.data.here || named on word.end", m.data, m.event, m.conf)
        ev_c82 == DocGuard("_event.data.held on answer.end", m.data, m.event, m.conf)
        ev_c84 == DocGuard("!named", m.data, m.event, m.conf)
        ev_c89 == DocGuard("_event.data.stand && owed on tokens.heard", m.data, m.event, m.conf)
        ev_c90 == DocGuard("_event.data.stand on tokens.heard", m.data, m.event, m.conf)
        ev_c93 == DocGuard("doubted", m.data, m.event, m.conf)
        ev_c94 == DocGuard("named && doubted", m.data, m.event, m.conf)
        ev_c95 == DocGuard("_event.data.ours && _event.data.rest on answer.end", m.data, m.event, m.conf)
        ev_c96 == DocGuard("_event.data.ours && _event.data.again on answer.end", m.data, m.event, m.conf)
        ev_c97 == DocGuard("said && partial && missing", m.data, m.event, m.conf)
        ev_c98 == DocGuard("_event.data.stand && partial on tokens.heard", m.data, m.event, m.conf)
        ev_c101 == DocGuard("_event.data.held on answer.end", m.data, m.event, m.conf)
        ev_c102 == DocGuard("here", m.data, m.event, m.conf)
        ev_c103 == DocGuard("here && asks < 4", m.data, m.event, m.conf)
        ev_c104 == DocGuard("asks >= 4", m.data, m.event, m.conf)
        ev_c106 == DocGuard("said && missing", m.data, m.event, m.conf)
        ev_c107 == DocGuard("_event.data.ours && _event.data.alone && owed on answer.end", m.data, m.event, m.conf)
        ev_c108 == DocGuard("_event.data.ours && _event.data.alone on answer.end", m.data, m.event, m.conf)
        ev_c109 == DocGuard("_event.data.ours && _event.data.rest on answer.end", m.data, m.event, m.conf)
        ev_c110 == DocGuard("_event.data.ours && (_event.data.again || answers) on answer.end", m.data, m.event, m.conf)
        ev_c111 == DocGuard("_event.data.ours on answer.end", m.data, m.event, m.conf)
        ev_c112 == DocGuard("here && (answers || (asks < 4 && !last))", m.data, m.event, m.conf)
        ev_c113 == DocGuard("here", m.data, m.event, m.conf)
        ev_c114 == DocGuard("_event.data.ours && _event.data.alone && owed on answer.end", m.data, m.event, m.conf)
        ev_c115 == DocGuard("_event.data.ours && _event.data.alone on answer.end", m.data, m.event, m.conf)
        ev_c116 == DocGuard("_event.data.ours && _event.data.rest on answer.end", m.data, m.event, m.conf)
        ev_c117 == DocGuard("_event.data.ours && (_event.data.again || answers) on answer.end", m.data, m.event, m.conf)
        ev_c119 == DocGuard("said && missing", m.data, m.event, m.conf)
        ev_c120 == DocGuard("_event.data.stand && !owed on tokens.heard", m.data, m.event, m.conf)
        ev_f1 == IF m.conf.s_None THEN (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) THEN 6 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) THEN 7 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) THEN 8 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c9.holds) THEN 9 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c10.holds) THEN 10 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c11.holds) THEN 11 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c12.holds) THEN 12 ELSE (IF (VariantTag(e) \in {"Ev_node_2ejoin"}) THEN 13 ELSE (IF (VariantTag(e) \in {"Ev_node_2eframe"}) THEN 1 ELSE (IF (VariantTag(e) \in {"Ev_node_2ehole"}) THEN 2 ELSE (IF (VariantTag(e) \in {"Ev_node_2eleft"}) THEN 3 ELSE (IF (VariantTag(e) \in {"Ev_node_2esilent"}) THEN 4 ELSE (IF (VariantTag(e) \in {"Ev_row_2etaken"}) THEN 5 ELSE 0))))))))))))) ELSE 0
        ev_f2 == IF m.conf.s_Here THEN (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) THEN 14 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) THEN 15 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) THEN 16 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) THEN 17 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) THEN 18 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) THEN 19 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) THEN 20 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) THEN 21 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) THEN 22 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) THEN 23 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) THEN 24 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) THEN 25 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) THEN 26 ELSE (IF (VariantTag(e) \in {"Ev_node_2ejoin"}) THEN 27 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) THEN 28 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) THEN 29 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c30.holds) THEN 30 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c31.holds) THEN 31 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c32.holds) THEN 32 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c33.holds) THEN 33 ELSE (IF (VariantTag(e) \in {"Ev_node_2eframe"}) THEN 34 ELSE (IF (VariantTag(e) \in {"Ev_node_2ehole"}) THEN 35 ELSE (IF (VariantTag(e) \in {"Ev_node_2eleft"}) THEN 36 ELSE (IF (VariantTag(e) \in {"Ev_node_2esilent"}) THEN 37 ELSE (IF (VariantTag(e) \in {"Ev_node_2eframe"}) THEN 1 ELSE (IF (VariantTag(e) \in {"Ev_node_2ehole"}) THEN 2 ELSE (IF (VariantTag(e) \in {"Ev_node_2eleft"}) THEN 3 ELSE (IF (VariantTag(e) \in {"Ev_node_2esilent"}) THEN 4 ELSE (IF (VariantTag(e) \in {"Ev_row_2etaken"}) THEN 5 ELSE 0))))))))))))))))))))))))))))) ELSE 0
        ev_f3 == IF m.conf.s_Doubt THEN (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) THEN 38 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) THEN 39 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) THEN 40 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) THEN 41 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) THEN 42 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) THEN 43 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) THEN 44 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) THEN 45 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) THEN 46 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) THEN 47 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) THEN 48 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) THEN 49 ELSE (IF ((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) THEN 50 ELSE (IF (VariantTag(e) \in {"Ev_node_2ejoin"}) THEN 51 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) THEN 52 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) THEN 53 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c54.holds) THEN 54 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c55.holds) THEN 55 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c56.holds) THEN 56 ELSE (IF ((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c57.holds) THEN 57 ELSE (IF (VariantTag(e) \in {"Ev_node_2eframe"}) THEN 58 ELSE (IF (VariantTag(e) \in {"Ev_node_2ehole"}) THEN 59 ELSE (IF (VariantTag(e) \in {"Ev_node_2eleft"}) THEN 60 ELSE (IF (VariantTag(e) \in {"Ev_row_2etaken"}) THEN 61 ELSE (IF (VariantTag(e) \in {"Ev_node_2eframe"}) THEN 1 ELSE (IF (VariantTag(e) \in {"Ev_node_2ehole"}) THEN 2 ELSE (IF (VariantTag(e) \in {"Ev_node_2eleft"}) THEN 3 ELSE (IF (VariantTag(e) \in {"Ev_node_2esilent"}) THEN 4 ELSE (IF (VariantTag(e) \in {"Ev_row_2etaken"}) THEN 5 ELSE 0))))))))))))))))))))))))))))) ELSE 0
        ev_f4 == IF m.conf.s_Right THEN (IF (VariantTag(e) \in {"Ev_known_2eback"}) THEN 92 ELSE (IF ((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) THEN 93 ELSE (IF ((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) THEN 94 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) THEN 95 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) THEN 96 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) THEN 97 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) THEN 98 ELSE (IF (VariantTag(e) \in {"Ev_tokens_2eheard"}) THEN 99 ELSE (IF (VariantTag(e) \in {"Ev_known_2eback"}) THEN 62 ELSE (IF (VariantTag(e) \in {"Ev_known_2emet"}) THEN 63 ELSE (IF (VariantTag(e) \in {"Ev_known_2estood"}) THEN 64 ELSE (IF (VariantTag(e) \in {"Ev_known_2eawaited"}) THEN 65 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunknown"}) THEN 66 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunproved"}) THEN 67 ELSE (IF ((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) THEN 68 ELSE (IF (VariantTag(e) \in {"Ev_known_2eother"}) THEN 69 ELSE (IF (VariantTag(e) \in {"Ev_known_2eformer"}) THEN 70 ELSE (IF (VariantTag(e) \in {"Ev_known_2ehole"}) THEN 71 ELSE (IF (VariantTag(e) \in {"Ev_known_2eskipped"}) THEN 72 ELSE (IF ((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) THEN 73 ELSE (IF (VariantTag(e) \in {"Ev_known_2ejoined"}) THEN 74 ELSE (IF (VariantTag(e) \in {"Ev_known_2egone"}) THEN 75 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) THEN 76 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) THEN 77 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) THEN 78 ELSE (IF (VariantTag(e) \in {"Ev_word_2etoken"}) THEN 79 ELSE (IF ((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) THEN 80 ELSE (IF (VariantTag(e) \in {"Ev_word_2eend"}) THEN 81 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) THEN 82 ELSE (IF (VariantTag(e) \in {"Ev_answer_2eend"}) THEN 83 ELSE (IF ((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) THEN 84 ELSE (IF (VariantTag(e) \in {"Ev_former_2eover"}) THEN 85 ELSE (IF (VariantTag(e) \in {"Ev_ask_2edue"}) THEN 86 ELSE (IF (VariantTag(e) \in {"Ev_window_2eover"}) THEN 87 ELSE (IF (VariantTag(e) \in {"Ev_beat_2eover"}) THEN 88 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) THEN 89 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.holds) THEN 90 ELSE (IF (VariantTag(e) \in {"Ev_tokens_2eheard"}) THEN 91 ELSE 0)))))))))))))))))))))))))))))))))))))) ELSE 0
        ev_f5 == IF m.conf.s_Awaited THEN (IF (VariantTag(e) \in {"Ev_known_2eskipped"}) THEN 100 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) THEN 101 ELSE (IF ((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) THEN 102 ELSE (IF (VariantTag(e) \in {"Ev_known_2eback"}) THEN 62 ELSE (IF (VariantTag(e) \in {"Ev_known_2emet"}) THEN 63 ELSE (IF (VariantTag(e) \in {"Ev_known_2estood"}) THEN 64 ELSE (IF (VariantTag(e) \in {"Ev_known_2eawaited"}) THEN 65 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunknown"}) THEN 66 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunproved"}) THEN 67 ELSE (IF ((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) THEN 68 ELSE (IF (VariantTag(e) \in {"Ev_known_2eother"}) THEN 69 ELSE (IF (VariantTag(e) \in {"Ev_known_2eformer"}) THEN 70 ELSE (IF (VariantTag(e) \in {"Ev_known_2ehole"}) THEN 71 ELSE (IF (VariantTag(e) \in {"Ev_known_2eskipped"}) THEN 72 ELSE (IF ((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) THEN 73 ELSE (IF (VariantTag(e) \in {"Ev_known_2ejoined"}) THEN 74 ELSE (IF (VariantTag(e) \in {"Ev_known_2egone"}) THEN 75 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) THEN 76 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) THEN 77 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) THEN 78 ELSE (IF (VariantTag(e) \in {"Ev_word_2etoken"}) THEN 79 ELSE (IF ((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) THEN 80 ELSE (IF (VariantTag(e) \in {"Ev_word_2eend"}) THEN 81 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) THEN 82 ELSE (IF (VariantTag(e) \in {"Ev_answer_2eend"}) THEN 83 ELSE (IF ((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) THEN 84 ELSE (IF (VariantTag(e) \in {"Ev_former_2eover"}) THEN 85 ELSE (IF (VariantTag(e) \in {"Ev_ask_2edue"}) THEN 86 ELSE (IF (VariantTag(e) \in {"Ev_window_2eover"}) THEN 87 ELSE (IF (VariantTag(e) \in {"Ev_beat_2eover"}) THEN 88 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) THEN 89 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.holds) THEN 90 ELSE (IF (VariantTag(e) \in {"Ev_tokens_2eheard"}) THEN 91 ELSE 0))))))))))))))))))))))))))))))))) ELSE 0
        ev_f6 == IF m.conf.s_ToAsk THEN (IF ((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) THEN 103 ELSE (IF ((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) THEN 104 ELSE (IF (VariantTag(e) \in {"Ev_known_2eback"}) THEN 62 ELSE (IF (VariantTag(e) \in {"Ev_known_2emet"}) THEN 63 ELSE (IF (VariantTag(e) \in {"Ev_known_2estood"}) THEN 64 ELSE (IF (VariantTag(e) \in {"Ev_known_2eawaited"}) THEN 65 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunknown"}) THEN 66 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunproved"}) THEN 67 ELSE (IF ((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) THEN 68 ELSE (IF (VariantTag(e) \in {"Ev_known_2eother"}) THEN 69 ELSE (IF (VariantTag(e) \in {"Ev_known_2eformer"}) THEN 70 ELSE (IF (VariantTag(e) \in {"Ev_known_2ehole"}) THEN 71 ELSE (IF (VariantTag(e) \in {"Ev_known_2eskipped"}) THEN 72 ELSE (IF ((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) THEN 73 ELSE (IF (VariantTag(e) \in {"Ev_known_2ejoined"}) THEN 74 ELSE (IF (VariantTag(e) \in {"Ev_known_2egone"}) THEN 75 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) THEN 76 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) THEN 77 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) THEN 78 ELSE (IF (VariantTag(e) \in {"Ev_word_2etoken"}) THEN 79 ELSE (IF ((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) THEN 80 ELSE (IF (VariantTag(e) \in {"Ev_word_2eend"}) THEN 81 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) THEN 82 ELSE (IF (VariantTag(e) \in {"Ev_answer_2eend"}) THEN 83 ELSE (IF ((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) THEN 84 ELSE (IF (VariantTag(e) \in {"Ev_former_2eover"}) THEN 85 ELSE (IF (VariantTag(e) \in {"Ev_ask_2edue"}) THEN 86 ELSE (IF (VariantTag(e) \in {"Ev_window_2eover"}) THEN 87 ELSE (IF (VariantTag(e) \in {"Ev_beat_2eover"}) THEN 88 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) THEN 89 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.holds) THEN 90 ELSE (IF (VariantTag(e) \in {"Ev_tokens_2eheard"}) THEN 91 ELSE 0)))))))))))))))))))))))))))))))) ELSE 0
        ev_f7 == IF m.conf.s_Waiting THEN (IF (VariantTag(e) \in {"Ev_known_2eskipped"}) THEN 105 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) THEN 106 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) THEN 107 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) THEN 108 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) THEN 109 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) THEN 110 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) THEN 111 ELSE (IF ((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) THEN 112 ELSE (IF ((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) THEN 113 ELSE (IF (VariantTag(e) \in {"Ev_known_2eback"}) THEN 62 ELSE (IF (VariantTag(e) \in {"Ev_known_2emet"}) THEN 63 ELSE (IF (VariantTag(e) \in {"Ev_known_2estood"}) THEN 64 ELSE (IF (VariantTag(e) \in {"Ev_known_2eawaited"}) THEN 65 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunknown"}) THEN 66 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunproved"}) THEN 67 ELSE (IF ((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) THEN 68 ELSE (IF (VariantTag(e) \in {"Ev_known_2eother"}) THEN 69 ELSE (IF (VariantTag(e) \in {"Ev_known_2eformer"}) THEN 70 ELSE (IF (VariantTag(e) \in {"Ev_known_2ehole"}) THEN 71 ELSE (IF (VariantTag(e) \in {"Ev_known_2eskipped"}) THEN 72 ELSE (IF ((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) THEN 73 ELSE (IF (VariantTag(e) \in {"Ev_known_2ejoined"}) THEN 74 ELSE (IF (VariantTag(e) \in {"Ev_known_2egone"}) THEN 75 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) THEN 76 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) THEN 77 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) THEN 78 ELSE (IF (VariantTag(e) \in {"Ev_word_2etoken"}) THEN 79 ELSE (IF ((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) THEN 80 ELSE (IF (VariantTag(e) \in {"Ev_word_2eend"}) THEN 81 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) THEN 82 ELSE (IF (VariantTag(e) \in {"Ev_answer_2eend"}) THEN 83 ELSE (IF ((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) THEN 84 ELSE (IF (VariantTag(e) \in {"Ev_former_2eover"}) THEN 85 ELSE (IF (VariantTag(e) \in {"Ev_ask_2edue"}) THEN 86 ELSE (IF (VariantTag(e) \in {"Ev_window_2eover"}) THEN 87 ELSE (IF (VariantTag(e) \in {"Ev_beat_2eover"}) THEN 88 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) THEN 89 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.holds) THEN 90 ELSE (IF (VariantTag(e) \in {"Ev_tokens_2eheard"}) THEN 91 ELSE 0))))))))))))))))))))))))))))))))))))))) ELSE 0
        ev_f8 == IF m.conf.s_NoWay THEN (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) THEN 114 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) THEN 115 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) THEN 116 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) THEN 117 ELSE (IF (VariantTag(e) \in {"Ev_beat_2eover"}) THEN 118 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) THEN 119 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) THEN 120 ELSE (IF (VariantTag(e) \in {"Ev_known_2eback"}) THEN 62 ELSE (IF (VariantTag(e) \in {"Ev_known_2emet"}) THEN 63 ELSE (IF (VariantTag(e) \in {"Ev_known_2estood"}) THEN 64 ELSE (IF (VariantTag(e) \in {"Ev_known_2eawaited"}) THEN 65 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunknown"}) THEN 66 ELSE (IF (VariantTag(e) \in {"Ev_known_2eunproved"}) THEN 67 ELSE (IF ((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) THEN 68 ELSE (IF (VariantTag(e) \in {"Ev_known_2eother"}) THEN 69 ELSE (IF (VariantTag(e) \in {"Ev_known_2eformer"}) THEN 70 ELSE (IF (VariantTag(e) \in {"Ev_known_2ehole"}) THEN 71 ELSE (IF (VariantTag(e) \in {"Ev_known_2eskipped"}) THEN 72 ELSE (IF ((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) THEN 73 ELSE (IF (VariantTag(e) \in {"Ev_known_2ejoined"}) THEN 74 ELSE (IF (VariantTag(e) \in {"Ev_known_2egone"}) THEN 75 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) THEN 76 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) THEN 77 ELSE (IF ((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) THEN 78 ELSE (IF (VariantTag(e) \in {"Ev_word_2etoken"}) THEN 79 ELSE (IF ((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) THEN 80 ELSE (IF (VariantTag(e) \in {"Ev_word_2eend"}) THEN 81 ELSE (IF ((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) THEN 82 ELSE (IF (VariantTag(e) \in {"Ev_answer_2eend"}) THEN 83 ELSE (IF ((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) THEN 84 ELSE (IF (VariantTag(e) \in {"Ev_former_2eover"}) THEN 85 ELSE (IF (VariantTag(e) \in {"Ev_ask_2edue"}) THEN 86 ELSE (IF (VariantTag(e) \in {"Ev_window_2eover"}) THEN 87 ELSE (IF (VariantTag(e) \in {"Ev_beat_2eover"}) THEN 88 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) THEN 89 ELSE (IF ((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.holds) THEN 90 ELSE (IF (VariantTag(e) \in {"Ev_tokens_2eheard"}) THEN 91 ELSE 0))))))))))))))))))))))))))))))))))))) ELSE 0
        ev_d1_1 == ((ev_f1 = 6) \/ (ev_f1 = 7) \/ (ev_f1 = 8) \/ (ev_f1 = 9) \/ (ev_f1 = 10) \/ (ev_f1 = 11) \/ (ev_f1 = 12) \/ (ev_f1 = 13))
        ev_d2_1 == ((ev_f2 = 36) \/ (ev_f2 = 37))
        ev_d3_1 == ((ev_f3 = 39) \/ (ev_f3 = 40) \/ (ev_f3 = 41) \/ (ev_f3 = 42) \/ (ev_f3 = 43) \/ (ev_f3 = 44) \/ (ev_f3 = 45) \/ (ev_f3 = 46) \/ (ev_f3 = 47) \/ (ev_f3 = 48) \/ (ev_f3 = 49) \/ (ev_f3 = 50) \/ (ev_f3 = 51) \/ (ev_f3 = 54) \/ (ev_f3 = 55) \/ (ev_f3 = 56) \/ (ev_f3 = 57) \/ (ev_f3 = 58) \/ (ev_f3 = 60) \/ (ev_f3 = 61))
        ev_d4_5 == ((ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 62) \/ (ev_f4 = 64) \/ (ev_f4 = 66) \/ (ev_f4 = 67) \/ (ev_f4 = 68) \/ (ev_f4 = 69) \/ (ev_f4 = 71) \/ (ev_f4 = 75) \/ (ev_f4 = 81) \/ (ev_f4 = 89))
        ev_d5_5 == ((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102) \/ (ev_f5 = 62) \/ (ev_f5 = 64) \/ (ev_f5 = 66) \/ (ev_f5 = 67) \/ (ev_f5 = 68) \/ (ev_f5 = 69) \/ (ev_f5 = 71) \/ (ev_f5 = 75) \/ (ev_f5 = 81) \/ (ev_f5 = 89))
        ev_d6_5 == ((ev_f6 = 103) \/ (ev_f6 = 104) \/ (ev_f6 = 62) \/ (ev_f6 = 64) \/ (ev_f6 = 66) \/ (ev_f6 = 67) \/ (ev_f6 = 68) \/ (ev_f6 = 69) \/ (ev_f6 = 71) \/ (ev_f6 = 75) \/ (ev_f6 = 81) \/ (ev_f6 = 89))
        ev_d7_5 == ((ev_f7 = 105) \/ (ev_f7 = 106) \/ (ev_f7 = 107) \/ (ev_f7 = 108) \/ (ev_f7 = 110) \/ (ev_f7 = 112) \/ (ev_f7 = 113) \/ (ev_f7 = 62) \/ (ev_f7 = 64) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 71) \/ (ev_f7 = 75) \/ (ev_f7 = 81) \/ (ev_f7 = 89))
        ev_d8_5 == ((ev_f8 = 114) \/ (ev_f8 = 115) \/ (ev_f8 = 117) \/ (ev_f8 = 119) \/ (ev_f8 = 120) \/ (ev_f8 = 62) \/ (ev_f8 = 64) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 71) \/ (ev_f8 = 75) \/ (ev_f8 = 81) \/ (ev_f8 = 89))
        ev_k1_1 == ((ev_f1 = 6) \/ (ev_f1 = 7) \/ (ev_f1 = 8) \/ (ev_f1 = 9) \/ (ev_f1 = 10) \/ (ev_f1 = 11) \/ (ev_f1 = 12) \/ (ev_f1 = 13) \/ (ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5))
        ev_b1 == (m.conf.s_None \/ m.conf.s_Here \/ m.conf.s_Doubt)
        ev_x2_1 == (ev_d2_1 /\ ev_d1_1 /\ ev_b1)
        ev_k2_2 == (((ev_f2 = 14) \/ (ev_f2 = 15) \/ (ev_f2 = 16) \/ (ev_f2 = 17) \/ (ev_f2 = 18) \/ (ev_f2 = 19) \/ (ev_f2 = 20) \/ (ev_f2 = 21) \/ (ev_f2 = 22) \/ (ev_f2 = 23) \/ (ev_f2 = 24) \/ (ev_f2 = 25) \/ (ev_f2 = 26) \/ (ev_f2 = 27) \/ (ev_f2 = 28) \/ (ev_f2 = 29) \/ (ev_f2 = 30) \/ (ev_f2 = 31) \/ (ev_f2 = 32) \/ (ev_f2 = 33) \/ (ev_f2 = 34) \/ (ev_f2 = 35) \/ (ev_f2 = 36) \/ (ev_f2 = 37) \/ (ev_f2 = 1) \/ (ev_f2 = 2) \/ (ev_f2 = 3) \/ (ev_f2 = 4) \/ (ev_f2 = 5)) /\ ~(((ev_f1 = 1) /\ (ev_f2 = 1)) \/ ((ev_f1 = 2) /\ (ev_f2 = 2)) \/ ((ev_f1 = 3) /\ (ev_f2 = 3)) \/ ((ev_f1 = 4) /\ (ev_f2 = 4)) \/ ((ev_f1 = 5) /\ (ev_f2 = 5))) /\ ~(RemoveConflicts /\ ev_k1_1 /\ ev_x2_1 /\ ((((ev_f2 = 1) \/ (ev_f2 = 2) \/ (ev_f2 = 3) \/ (ev_f2 = 4) \/ (ev_f2 = 5)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5))) \/ (((ev_f2 = 1) \/ (ev_f2 = 2) \/ (ev_f2 = 3) \/ (ev_f2 = 4) \/ (ev_f2 = 5)) /\ ((ev_f1 = 6) \/ (ev_f1 = 7) \/ (ev_f1 = 8) \/ (ev_f1 = 9) \/ (ev_f1 = 10) \/ (ev_f1 = 11) \/ (ev_f1 = 12) \/ (ev_f1 = 13))) \/ (((ev_f2 = 14) \/ (ev_f2 = 15) \/ (ev_f2 = 16) \/ (ev_f2 = 17) \/ (ev_f2 = 18) \/ (ev_f2 = 19) \/ (ev_f2 = 20) \/ (ev_f2 = 21) \/ (ev_f2 = 22) \/ (ev_f2 = 23) \/ (ev_f2 = 24) \/ (ev_f2 = 25) \/ (ev_f2 = 26) \/ (ev_f2 = 27) \/ (ev_f2 = 28) \/ (ev_f2 = 29) \/ (ev_f2 = 30) \/ (ev_f2 = 31) \/ (ev_f2 = 32) \/ (ev_f2 = 33) \/ (ev_f2 = 34) \/ (ev_f2 = 35) \/ (ev_f2 = 36) \/ (ev_f2 = 37)) /\ ((ev_f1 = 6) \/ (ev_f1 = 7) \/ (ev_f1 = 8) \/ (ev_f1 = 9) \/ (ev_f1 = 10) \/ (ev_f1 = 11) \/ (ev_f1 = 12) \/ (ev_f1 = 13))))))
        ev_k2_1 == (ev_k1_1 /\ ~(RemoveConflicts /\ ev_k2_2 /\ ev_x2_1))
        ev_x3_1 == (ev_d3_1 /\ ev_d1_1 /\ ev_b1)
        ev_x3_2 == (ev_d3_1 /\ ev_d2_1 /\ ev_b1)
        ev_k3_3 == (((ev_f3 = 38) \/ (ev_f3 = 39) \/ (ev_f3 = 40) \/ (ev_f3 = 41) \/ (ev_f3 = 42) \/ (ev_f3 = 43) \/ (ev_f3 = 44) \/ (ev_f3 = 45) \/ (ev_f3 = 46) \/ (ev_f3 = 47) \/ (ev_f3 = 48) \/ (ev_f3 = 49) \/ (ev_f3 = 50) \/ (ev_f3 = 51) \/ (ev_f3 = 52) \/ (ev_f3 = 53) \/ (ev_f3 = 54) \/ (ev_f3 = 55) \/ (ev_f3 = 56) \/ (ev_f3 = 57) \/ (ev_f3 = 58) \/ (ev_f3 = 59) \/ (ev_f3 = 60) \/ (ev_f3 = 61) \/ (ev_f3 = 1) \/ (ev_f3 = 2) \/ (ev_f3 = 3) \/ (ev_f3 = 4) \/ (ev_f3 = 5)) /\ ~(((ev_f1 = 1) /\ (ev_f3 = 1)) \/ ((ev_f1 = 2) /\ (ev_f3 = 2)) \/ ((ev_f1 = 3) /\ (ev_f3 = 3)) \/ ((ev_f1 = 4) /\ (ev_f3 = 4)) \/ ((ev_f1 = 5) /\ (ev_f3 = 5))) /\ ~(((ev_f2 = 1) /\ (ev_f3 = 1)) \/ ((ev_f2 = 2) /\ (ev_f3 = 2)) \/ ((ev_f2 = 3) /\ (ev_f3 = 3)) \/ ((ev_f2 = 4) /\ (ev_f3 = 4)) \/ ((ev_f2 = 5) /\ (ev_f3 = 5))) /\ ~(RemoveConflicts /\ ((ev_k2_1 /\ ev_x3_1 /\ ((((ev_f3 = 1) \/ (ev_f3 = 2) \/ (ev_f3 = 3) \/ (ev_f3 = 4) \/ (ev_f3 = 5)) /\ ((ev_f1 = 1) \/ (ev_f1 = 2) \/ (ev_f1 = 3) \/ (ev_f1 = 4) \/ (ev_f1 = 5))) \/ (((ev_f3 = 1) \/ (ev_f3 = 2) \/ (ev_f3 = 3) \/ (ev_f3 = 4) \/ (ev_f3 = 5)) /\ ((ev_f1 = 6) \/ (ev_f1 = 7) \/ (ev_f1 = 8) \/ (ev_f1 = 9) \/ (ev_f1 = 10) \/ (ev_f1 = 11) \/ (ev_f1 = 12) \/ (ev_f1 = 13))) \/ (((ev_f3 = 38) \/ (ev_f3 = 39) \/ (ev_f3 = 40) \/ (ev_f3 = 41) \/ (ev_f3 = 42) \/ (ev_f3 = 43) \/ (ev_f3 = 44) \/ (ev_f3 = 45) \/ (ev_f3 = 46) \/ (ev_f3 = 47) \/ (ev_f3 = 48) \/ (ev_f3 = 49) \/ (ev_f3 = 50) \/ (ev_f3 = 51) \/ (ev_f3 = 52) \/ (ev_f3 = 53) \/ (ev_f3 = 54) \/ (ev_f3 = 55) \/ (ev_f3 = 56) \/ (ev_f3 = 57) \/ (ev_f3 = 58) \/ (ev_f3 = 59) \/ (ev_f3 = 60) \/ (ev_f3 = 61)) /\ ((ev_f1 = 6) \/ (ev_f1 = 7) \/ (ev_f1 = 8) \/ (ev_f1 = 9) \/ (ev_f1 = 10) \/ (ev_f1 = 11) \/ (ev_f1 = 12) \/ (ev_f1 = 13))))) \/ (ev_k2_2 /\ ev_x3_2 /\ ((((ev_f3 = 1) \/ (ev_f3 = 2) \/ (ev_f3 = 3) \/ (ev_f3 = 4) \/ (ev_f3 = 5)) /\ ((ev_f2 = 1) \/ (ev_f2 = 2) \/ (ev_f2 = 3) \/ (ev_f2 = 4) \/ (ev_f2 = 5))) \/ (((ev_f3 = 1) \/ (ev_f3 = 2) \/ (ev_f3 = 3) \/ (ev_f3 = 4) \/ (ev_f3 = 5)) /\ ((ev_f2 = 14) \/ (ev_f2 = 15) \/ (ev_f2 = 16) \/ (ev_f2 = 17) \/ (ev_f2 = 18) \/ (ev_f2 = 19) \/ (ev_f2 = 20) \/ (ev_f2 = 21) \/ (ev_f2 = 22) \/ (ev_f2 = 23) \/ (ev_f2 = 24) \/ (ev_f2 = 25) \/ (ev_f2 = 26) \/ (ev_f2 = 27) \/ (ev_f2 = 28) \/ (ev_f2 = 29) \/ (ev_f2 = 30) \/ (ev_f2 = 31) \/ (ev_f2 = 32) \/ (ev_f2 = 33) \/ (ev_f2 = 34) \/ (ev_f2 = 35) \/ (ev_f2 = 36) \/ (ev_f2 = 37))) \/ (((ev_f3 = 38) \/ (ev_f3 = 39) \/ (ev_f3 = 40) \/ (ev_f3 = 41) \/ (ev_f3 = 42) \/ (ev_f3 = 43) \/ (ev_f3 = 44) \/ (ev_f3 = 45) \/ (ev_f3 = 46) \/ (ev_f3 = 47) \/ (ev_f3 = 48) \/ (ev_f3 = 49) \/ (ev_f3 = 50) \/ (ev_f3 = 51) \/ (ev_f3 = 52) \/ (ev_f3 = 53) \/ (ev_f3 = 54) \/ (ev_f3 = 55) \/ (ev_f3 = 56) \/ (ev_f3 = 57) \/ (ev_f3 = 58) \/ (ev_f3 = 59) \/ (ev_f3 = 60) \/ (ev_f3 = 61)) /\ ((ev_f2 = 14) \/ (ev_f2 = 15) \/ (ev_f2 = 16) \/ (ev_f2 = 17) \/ (ev_f2 = 18) \/ (ev_f2 = 19) \/ (ev_f2 = 20) \/ (ev_f2 = 21) \/ (ev_f2 = 22) \/ (ev_f2 = 23) \/ (ev_f2 = 24) \/ (ev_f2 = 25) \/ (ev_f2 = 26) \/ (ev_f2 = 27) \/ (ev_f2 = 28) \/ (ev_f2 = 29) \/ (ev_f2 = 30) \/ (ev_f2 = 31) \/ (ev_f2 = 32) \/ (ev_f2 = 33) \/ (ev_f2 = 34) \/ (ev_f2 = 35) \/ (ev_f2 = 36) \/ (ev_f2 = 37))))))))
        ev_k3_1 == (ev_k2_1 /\ ~(RemoveConflicts /\ ev_k3_3 /\ ev_x3_1))
        ev_k3_2 == (ev_k2_2 /\ ~(RemoveConflicts /\ ev_k3_3 /\ ev_x3_2))
        ev_k4_4 == ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99) \/ (ev_f4 = 62) \/ (ev_f4 = 63) \/ (ev_f4 = 64) \/ (ev_f4 = 65) \/ (ev_f4 = 66) \/ (ev_f4 = 67) \/ (ev_f4 = 68) \/ (ev_f4 = 69) \/ (ev_f4 = 70) \/ (ev_f4 = 71) \/ (ev_f4 = 72) \/ (ev_f4 = 73) \/ (ev_f4 = 74) \/ (ev_f4 = 75) \/ (ev_f4 = 76) \/ (ev_f4 = 77) \/ (ev_f4 = 78) \/ (ev_f4 = 79) \/ (ev_f4 = 80) \/ (ev_f4 = 81) \/ (ev_f4 = 82) \/ (ev_f4 = 83) \/ (ev_f4 = 84) \/ (ev_f4 = 85) \/ (ev_f4 = 86) \/ (ev_f4 = 87) \/ (ev_f4 = 88) \/ (ev_f4 = 89) \/ (ev_f4 = 90) \/ (ev_f4 = 91))
        ev_b5 == (m.conf.s_Right \/ m.conf.s_Awaited \/ m.conf.s_ToAsk \/ m.conf.s_Waiting \/ m.conf.s_NoWay)
        ev_x5_4 == (ev_d5_5 /\ ev_d4_5 /\ ev_b5)
        ev_k5_5 == (((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102) \/ (ev_f5 = 62) \/ (ev_f5 = 63) \/ (ev_f5 = 64) \/ (ev_f5 = 65) \/ (ev_f5 = 66) \/ (ev_f5 = 67) \/ (ev_f5 = 68) \/ (ev_f5 = 69) \/ (ev_f5 = 70) \/ (ev_f5 = 71) \/ (ev_f5 = 72) \/ (ev_f5 = 73) \/ (ev_f5 = 74) \/ (ev_f5 = 75) \/ (ev_f5 = 76) \/ (ev_f5 = 77) \/ (ev_f5 = 78) \/ (ev_f5 = 79) \/ (ev_f5 = 80) \/ (ev_f5 = 81) \/ (ev_f5 = 82) \/ (ev_f5 = 83) \/ (ev_f5 = 84) \/ (ev_f5 = 85) \/ (ev_f5 = 86) \/ (ev_f5 = 87) \/ (ev_f5 = 88) \/ (ev_f5 = 89) \/ (ev_f5 = 90) \/ (ev_f5 = 91)) /\ ~(((ev_f4 = 62) /\ (ev_f5 = 62)) \/ ((ev_f4 = 63) /\ (ev_f5 = 63)) \/ ((ev_f4 = 64) /\ (ev_f5 = 64)) \/ ((ev_f4 = 65) /\ (ev_f5 = 65)) \/ ((ev_f4 = 66) /\ (ev_f5 = 66)) \/ ((ev_f4 = 67) /\ (ev_f5 = 67)) \/ ((ev_f4 = 68) /\ (ev_f5 = 68)) \/ ((ev_f4 = 69) /\ (ev_f5 = 69)) \/ ((ev_f4 = 70) /\ (ev_f5 = 70)) \/ ((ev_f4 = 71) /\ (ev_f5 = 71)) \/ ((ev_f4 = 72) /\ (ev_f5 = 72)) \/ ((ev_f4 = 73) /\ (ev_f5 = 73)) \/ ((ev_f4 = 74) /\ (ev_f5 = 74)) \/ ((ev_f4 = 75) /\ (ev_f5 = 75)) \/ ((ev_f4 = 76) /\ (ev_f5 = 76)) \/ ((ev_f4 = 77) /\ (ev_f5 = 77)) \/ ((ev_f4 = 78) /\ (ev_f5 = 78)) \/ ((ev_f4 = 79) /\ (ev_f5 = 79)) \/ ((ev_f4 = 80) /\ (ev_f5 = 80)) \/ ((ev_f4 = 81) /\ (ev_f5 = 81)) \/ ((ev_f4 = 82) /\ (ev_f5 = 82)) \/ ((ev_f4 = 83) /\ (ev_f5 = 83)) \/ ((ev_f4 = 84) /\ (ev_f5 = 84)) \/ ((ev_f4 = 85) /\ (ev_f5 = 85)) \/ ((ev_f4 = 86) /\ (ev_f5 = 86)) \/ ((ev_f4 = 87) /\ (ev_f5 = 87)) \/ ((ev_f4 = 88) /\ (ev_f5 = 88)) \/ ((ev_f4 = 89) /\ (ev_f5 = 89)) \/ ((ev_f4 = 90) /\ (ev_f5 = 90)) \/ ((ev_f4 = 91) /\ (ev_f5 = 91))) /\ ~(RemoveConflicts /\ ev_k4_4 /\ ev_x5_4 /\ ((((ev_f5 = 62) \/ (ev_f5 = 63) \/ (ev_f5 = 64) \/ (ev_f5 = 65) \/ (ev_f5 = 66) \/ (ev_f5 = 67) \/ (ev_f5 = 68) \/ (ev_f5 = 69) \/ (ev_f5 = 70) \/ (ev_f5 = 71) \/ (ev_f5 = 72) \/ (ev_f5 = 73) \/ (ev_f5 = 74) \/ (ev_f5 = 75) \/ (ev_f5 = 76) \/ (ev_f5 = 77) \/ (ev_f5 = 78) \/ (ev_f5 = 79) \/ (ev_f5 = 80) \/ (ev_f5 = 81) \/ (ev_f5 = 82) \/ (ev_f5 = 83) \/ (ev_f5 = 84) \/ (ev_f5 = 85) \/ (ev_f5 = 86) \/ (ev_f5 = 87) \/ (ev_f5 = 88) \/ (ev_f5 = 89) \/ (ev_f5 = 90) \/ (ev_f5 = 91)) /\ ((ev_f4 = 62) \/ (ev_f4 = 63) \/ (ev_f4 = 64) \/ (ev_f4 = 65) \/ (ev_f4 = 66) \/ (ev_f4 = 67) \/ (ev_f4 = 68) \/ (ev_f4 = 69) \/ (ev_f4 = 70) \/ (ev_f4 = 71) \/ (ev_f4 = 72) \/ (ev_f4 = 73) \/ (ev_f4 = 74) \/ (ev_f4 = 75) \/ (ev_f4 = 76) \/ (ev_f4 = 77) \/ (ev_f4 = 78) \/ (ev_f4 = 79) \/ (ev_f4 = 80) \/ (ev_f4 = 81) \/ (ev_f4 = 82) \/ (ev_f4 = 83) \/ (ev_f4 = 84) \/ (ev_f4 = 85) \/ (ev_f4 = 86) \/ (ev_f4 = 87) \/ (ev_f4 = 88) \/ (ev_f4 = 89) \/ (ev_f4 = 90) \/ (ev_f4 = 91))) \/ (((ev_f5 = 62) \/ (ev_f5 = 63) \/ (ev_f5 = 64) \/ (ev_f5 = 65) \/ (ev_f5 = 66) \/ (ev_f5 = 67) \/ (ev_f5 = 68) \/ (ev_f5 = 69) \/ (ev_f5 = 70) \/ (ev_f5 = 71) \/ (ev_f5 = 72) \/ (ev_f5 = 73) \/ (ev_f5 = 74) \/ (ev_f5 = 75) \/ (ev_f5 = 76) \/ (ev_f5 = 77) \/ (ev_f5 = 78) \/ (ev_f5 = 79) \/ (ev_f5 = 80) \/ (ev_f5 = 81) \/ (ev_f5 = 82) \/ (ev_f5 = 83) \/ (ev_f5 = 84) \/ (ev_f5 = 85) \/ (ev_f5 = 86) \/ (ev_f5 = 87) \/ (ev_f5 = 88) \/ (ev_f5 = 89) \/ (ev_f5 = 90) \/ (ev_f5 = 91)) /\ ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99))) \/ (((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102)) /\ ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99))))))
        ev_k5_4 == (ev_k4_4 /\ ~(RemoveConflicts /\ ev_k5_5 /\ ev_x5_4))
        ev_x6_4 == (ev_d6_5 /\ ev_d4_5 /\ ev_b5)
        ev_x6_5 == (ev_d6_5 /\ ev_d5_5 /\ ev_b5)
        ev_k6_6 == (((ev_f6 = 103) \/ (ev_f6 = 104) \/ (ev_f6 = 62) \/ (ev_f6 = 63) \/ (ev_f6 = 64) \/ (ev_f6 = 65) \/ (ev_f6 = 66) \/ (ev_f6 = 67) \/ (ev_f6 = 68) \/ (ev_f6 = 69) \/ (ev_f6 = 70) \/ (ev_f6 = 71) \/ (ev_f6 = 72) \/ (ev_f6 = 73) \/ (ev_f6 = 74) \/ (ev_f6 = 75) \/ (ev_f6 = 76) \/ (ev_f6 = 77) \/ (ev_f6 = 78) \/ (ev_f6 = 79) \/ (ev_f6 = 80) \/ (ev_f6 = 81) \/ (ev_f6 = 82) \/ (ev_f6 = 83) \/ (ev_f6 = 84) \/ (ev_f6 = 85) \/ (ev_f6 = 86) \/ (ev_f6 = 87) \/ (ev_f6 = 88) \/ (ev_f6 = 89) \/ (ev_f6 = 90) \/ (ev_f6 = 91)) /\ ~(((ev_f4 = 62) /\ (ev_f6 = 62)) \/ ((ev_f4 = 63) /\ (ev_f6 = 63)) \/ ((ev_f4 = 64) /\ (ev_f6 = 64)) \/ ((ev_f4 = 65) /\ (ev_f6 = 65)) \/ ((ev_f4 = 66) /\ (ev_f6 = 66)) \/ ((ev_f4 = 67) /\ (ev_f6 = 67)) \/ ((ev_f4 = 68) /\ (ev_f6 = 68)) \/ ((ev_f4 = 69) /\ (ev_f6 = 69)) \/ ((ev_f4 = 70) /\ (ev_f6 = 70)) \/ ((ev_f4 = 71) /\ (ev_f6 = 71)) \/ ((ev_f4 = 72) /\ (ev_f6 = 72)) \/ ((ev_f4 = 73) /\ (ev_f6 = 73)) \/ ((ev_f4 = 74) /\ (ev_f6 = 74)) \/ ((ev_f4 = 75) /\ (ev_f6 = 75)) \/ ((ev_f4 = 76) /\ (ev_f6 = 76)) \/ ((ev_f4 = 77) /\ (ev_f6 = 77)) \/ ((ev_f4 = 78) /\ (ev_f6 = 78)) \/ ((ev_f4 = 79) /\ (ev_f6 = 79)) \/ ((ev_f4 = 80) /\ (ev_f6 = 80)) \/ ((ev_f4 = 81) /\ (ev_f6 = 81)) \/ ((ev_f4 = 82) /\ (ev_f6 = 82)) \/ ((ev_f4 = 83) /\ (ev_f6 = 83)) \/ ((ev_f4 = 84) /\ (ev_f6 = 84)) \/ ((ev_f4 = 85) /\ (ev_f6 = 85)) \/ ((ev_f4 = 86) /\ (ev_f6 = 86)) \/ ((ev_f4 = 87) /\ (ev_f6 = 87)) \/ ((ev_f4 = 88) /\ (ev_f6 = 88)) \/ ((ev_f4 = 89) /\ (ev_f6 = 89)) \/ ((ev_f4 = 90) /\ (ev_f6 = 90)) \/ ((ev_f4 = 91) /\ (ev_f6 = 91))) /\ ~(((ev_f5 = 62) /\ (ev_f6 = 62)) \/ ((ev_f5 = 63) /\ (ev_f6 = 63)) \/ ((ev_f5 = 64) /\ (ev_f6 = 64)) \/ ((ev_f5 = 65) /\ (ev_f6 = 65)) \/ ((ev_f5 = 66) /\ (ev_f6 = 66)) \/ ((ev_f5 = 67) /\ (ev_f6 = 67)) \/ ((ev_f5 = 68) /\ (ev_f6 = 68)) \/ ((ev_f5 = 69) /\ (ev_f6 = 69)) \/ ((ev_f5 = 70) /\ (ev_f6 = 70)) \/ ((ev_f5 = 71) /\ (ev_f6 = 71)) \/ ((ev_f5 = 72) /\ (ev_f6 = 72)) \/ ((ev_f5 = 73) /\ (ev_f6 = 73)) \/ ((ev_f5 = 74) /\ (ev_f6 = 74)) \/ ((ev_f5 = 75) /\ (ev_f6 = 75)) \/ ((ev_f5 = 76) /\ (ev_f6 = 76)) \/ ((ev_f5 = 77) /\ (ev_f6 = 77)) \/ ((ev_f5 = 78) /\ (ev_f6 = 78)) \/ ((ev_f5 = 79) /\ (ev_f6 = 79)) \/ ((ev_f5 = 80) /\ (ev_f6 = 80)) \/ ((ev_f5 = 81) /\ (ev_f6 = 81)) \/ ((ev_f5 = 82) /\ (ev_f6 = 82)) \/ ((ev_f5 = 83) /\ (ev_f6 = 83)) \/ ((ev_f5 = 84) /\ (ev_f6 = 84)) \/ ((ev_f5 = 85) /\ (ev_f6 = 85)) \/ ((ev_f5 = 86) /\ (ev_f6 = 86)) \/ ((ev_f5 = 87) /\ (ev_f6 = 87)) \/ ((ev_f5 = 88) /\ (ev_f6 = 88)) \/ ((ev_f5 = 89) /\ (ev_f6 = 89)) \/ ((ev_f5 = 90) /\ (ev_f6 = 90)) \/ ((ev_f5 = 91) /\ (ev_f6 = 91))) /\ ~(RemoveConflicts /\ ((ev_k5_4 /\ ev_x6_4 /\ ((((ev_f6 = 62) \/ (ev_f6 = 63) \/ (ev_f6 = 64) \/ (ev_f6 = 65) \/ (ev_f6 = 66) \/ (ev_f6 = 67) \/ (ev_f6 = 68) \/ (ev_f6 = 69) \/ (ev_f6 = 70) \/ (ev_f6 = 71) \/ (ev_f6 = 72) \/ (ev_f6 = 73) \/ (ev_f6 = 74) \/ (ev_f6 = 75) \/ (ev_f6 = 76) \/ (ev_f6 = 77) \/ (ev_f6 = 78) \/ (ev_f6 = 79) \/ (ev_f6 = 80) \/ (ev_f6 = 81) \/ (ev_f6 = 82) \/ (ev_f6 = 83) \/ (ev_f6 = 84) \/ (ev_f6 = 85) \/ (ev_f6 = 86) \/ (ev_f6 = 87) \/ (ev_f6 = 88) \/ (ev_f6 = 89) \/ (ev_f6 = 90) \/ (ev_f6 = 91)) /\ ((ev_f4 = 62) \/ (ev_f4 = 63) \/ (ev_f4 = 64) \/ (ev_f4 = 65) \/ (ev_f4 = 66) \/ (ev_f4 = 67) \/ (ev_f4 = 68) \/ (ev_f4 = 69) \/ (ev_f4 = 70) \/ (ev_f4 = 71) \/ (ev_f4 = 72) \/ (ev_f4 = 73) \/ (ev_f4 = 74) \/ (ev_f4 = 75) \/ (ev_f4 = 76) \/ (ev_f4 = 77) \/ (ev_f4 = 78) \/ (ev_f4 = 79) \/ (ev_f4 = 80) \/ (ev_f4 = 81) \/ (ev_f4 = 82) \/ (ev_f4 = 83) \/ (ev_f4 = 84) \/ (ev_f4 = 85) \/ (ev_f4 = 86) \/ (ev_f4 = 87) \/ (ev_f4 = 88) \/ (ev_f4 = 89) \/ (ev_f4 = 90) \/ (ev_f4 = 91))) \/ (((ev_f6 = 62) \/ (ev_f6 = 63) \/ (ev_f6 = 64) \/ (ev_f6 = 65) \/ (ev_f6 = 66) \/ (ev_f6 = 67) \/ (ev_f6 = 68) \/ (ev_f6 = 69) \/ (ev_f6 = 70) \/ (ev_f6 = 71) \/ (ev_f6 = 72) \/ (ev_f6 = 73) \/ (ev_f6 = 74) \/ (ev_f6 = 75) \/ (ev_f6 = 76) \/ (ev_f6 = 77) \/ (ev_f6 = 78) \/ (ev_f6 = 79) \/ (ev_f6 = 80) \/ (ev_f6 = 81) \/ (ev_f6 = 82) \/ (ev_f6 = 83) \/ (ev_f6 = 84) \/ (ev_f6 = 85) \/ (ev_f6 = 86) \/ (ev_f6 = 87) \/ (ev_f6 = 88) \/ (ev_f6 = 89) \/ (ev_f6 = 90) \/ (ev_f6 = 91)) /\ ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99))) \/ (((ev_f6 = 103) \/ (ev_f6 = 104)) /\ ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99))))) \/ (ev_k5_5 /\ ev_x6_5 /\ ((((ev_f6 = 62) \/ (ev_f6 = 63) \/ (ev_f6 = 64) \/ (ev_f6 = 65) \/ (ev_f6 = 66) \/ (ev_f6 = 67) \/ (ev_f6 = 68) \/ (ev_f6 = 69) \/ (ev_f6 = 70) \/ (ev_f6 = 71) \/ (ev_f6 = 72) \/ (ev_f6 = 73) \/ (ev_f6 = 74) \/ (ev_f6 = 75) \/ (ev_f6 = 76) \/ (ev_f6 = 77) \/ (ev_f6 = 78) \/ (ev_f6 = 79) \/ (ev_f6 = 80) \/ (ev_f6 = 81) \/ (ev_f6 = 82) \/ (ev_f6 = 83) \/ (ev_f6 = 84) \/ (ev_f6 = 85) \/ (ev_f6 = 86) \/ (ev_f6 = 87) \/ (ev_f6 = 88) \/ (ev_f6 = 89) \/ (ev_f6 = 90) \/ (ev_f6 = 91)) /\ ((ev_f5 = 62) \/ (ev_f5 = 63) \/ (ev_f5 = 64) \/ (ev_f5 = 65) \/ (ev_f5 = 66) \/ (ev_f5 = 67) \/ (ev_f5 = 68) \/ (ev_f5 = 69) \/ (ev_f5 = 70) \/ (ev_f5 = 71) \/ (ev_f5 = 72) \/ (ev_f5 = 73) \/ (ev_f5 = 74) \/ (ev_f5 = 75) \/ (ev_f5 = 76) \/ (ev_f5 = 77) \/ (ev_f5 = 78) \/ (ev_f5 = 79) \/ (ev_f5 = 80) \/ (ev_f5 = 81) \/ (ev_f5 = 82) \/ (ev_f5 = 83) \/ (ev_f5 = 84) \/ (ev_f5 = 85) \/ (ev_f5 = 86) \/ (ev_f5 = 87) \/ (ev_f5 = 88) \/ (ev_f5 = 89) \/ (ev_f5 = 90) \/ (ev_f5 = 91))) \/ (((ev_f6 = 62) \/ (ev_f6 = 63) \/ (ev_f6 = 64) \/ (ev_f6 = 65) \/ (ev_f6 = 66) \/ (ev_f6 = 67) \/ (ev_f6 = 68) \/ (ev_f6 = 69) \/ (ev_f6 = 70) \/ (ev_f6 = 71) \/ (ev_f6 = 72) \/ (ev_f6 = 73) \/ (ev_f6 = 74) \/ (ev_f6 = 75) \/ (ev_f6 = 76) \/ (ev_f6 = 77) \/ (ev_f6 = 78) \/ (ev_f6 = 79) \/ (ev_f6 = 80) \/ (ev_f6 = 81) \/ (ev_f6 = 82) \/ (ev_f6 = 83) \/ (ev_f6 = 84) \/ (ev_f6 = 85) \/ (ev_f6 = 86) \/ (ev_f6 = 87) \/ (ev_f6 = 88) \/ (ev_f6 = 89) \/ (ev_f6 = 90) \/ (ev_f6 = 91)) /\ ((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102))) \/ (((ev_f6 = 103) \/ (ev_f6 = 104)) /\ ((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102))))))))
        ev_k6_4 == (ev_k5_4 /\ ~(RemoveConflicts /\ ev_k6_6 /\ ev_x6_4))
        ev_k6_5 == (ev_k5_5 /\ ~(RemoveConflicts /\ ev_k6_6 /\ ev_x6_5))
        ev_x7_4 == (ev_d7_5 /\ ev_d4_5 /\ ev_b5)
        ev_x7_5 == (ev_d7_5 /\ ev_d5_5 /\ ev_b5)
        ev_x7_6 == (ev_d7_5 /\ ev_d6_5 /\ ev_b5)
        ev_k7_7 == (((ev_f7 = 105) \/ (ev_f7 = 106) \/ (ev_f7 = 107) \/ (ev_f7 = 108) \/ (ev_f7 = 109) \/ (ev_f7 = 110) \/ (ev_f7 = 111) \/ (ev_f7 = 112) \/ (ev_f7 = 113) \/ (ev_f7 = 62) \/ (ev_f7 = 63) \/ (ev_f7 = 64) \/ (ev_f7 = 65) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 70) \/ (ev_f7 = 71) \/ (ev_f7 = 72) \/ (ev_f7 = 73) \/ (ev_f7 = 74) \/ (ev_f7 = 75) \/ (ev_f7 = 76) \/ (ev_f7 = 77) \/ (ev_f7 = 78) \/ (ev_f7 = 79) \/ (ev_f7 = 80) \/ (ev_f7 = 81) \/ (ev_f7 = 82) \/ (ev_f7 = 83) \/ (ev_f7 = 84) \/ (ev_f7 = 85) \/ (ev_f7 = 86) \/ (ev_f7 = 87) \/ (ev_f7 = 88) \/ (ev_f7 = 89) \/ (ev_f7 = 90) \/ (ev_f7 = 91)) /\ ~(((ev_f4 = 62) /\ (ev_f7 = 62)) \/ ((ev_f4 = 63) /\ (ev_f7 = 63)) \/ ((ev_f4 = 64) /\ (ev_f7 = 64)) \/ ((ev_f4 = 65) /\ (ev_f7 = 65)) \/ ((ev_f4 = 66) /\ (ev_f7 = 66)) \/ ((ev_f4 = 67) /\ (ev_f7 = 67)) \/ ((ev_f4 = 68) /\ (ev_f7 = 68)) \/ ((ev_f4 = 69) /\ (ev_f7 = 69)) \/ ((ev_f4 = 70) /\ (ev_f7 = 70)) \/ ((ev_f4 = 71) /\ (ev_f7 = 71)) \/ ((ev_f4 = 72) /\ (ev_f7 = 72)) \/ ((ev_f4 = 73) /\ (ev_f7 = 73)) \/ ((ev_f4 = 74) /\ (ev_f7 = 74)) \/ ((ev_f4 = 75) /\ (ev_f7 = 75)) \/ ((ev_f4 = 76) /\ (ev_f7 = 76)) \/ ((ev_f4 = 77) /\ (ev_f7 = 77)) \/ ((ev_f4 = 78) /\ (ev_f7 = 78)) \/ ((ev_f4 = 79) /\ (ev_f7 = 79)) \/ ((ev_f4 = 80) /\ (ev_f7 = 80)) \/ ((ev_f4 = 81) /\ (ev_f7 = 81)) \/ ((ev_f4 = 82) /\ (ev_f7 = 82)) \/ ((ev_f4 = 83) /\ (ev_f7 = 83)) \/ ((ev_f4 = 84) /\ (ev_f7 = 84)) \/ ((ev_f4 = 85) /\ (ev_f7 = 85)) \/ ((ev_f4 = 86) /\ (ev_f7 = 86)) \/ ((ev_f4 = 87) /\ (ev_f7 = 87)) \/ ((ev_f4 = 88) /\ (ev_f7 = 88)) \/ ((ev_f4 = 89) /\ (ev_f7 = 89)) \/ ((ev_f4 = 90) /\ (ev_f7 = 90)) \/ ((ev_f4 = 91) /\ (ev_f7 = 91))) /\ ~(((ev_f5 = 62) /\ (ev_f7 = 62)) \/ ((ev_f5 = 63) /\ (ev_f7 = 63)) \/ ((ev_f5 = 64) /\ (ev_f7 = 64)) \/ ((ev_f5 = 65) /\ (ev_f7 = 65)) \/ ((ev_f5 = 66) /\ (ev_f7 = 66)) \/ ((ev_f5 = 67) /\ (ev_f7 = 67)) \/ ((ev_f5 = 68) /\ (ev_f7 = 68)) \/ ((ev_f5 = 69) /\ (ev_f7 = 69)) \/ ((ev_f5 = 70) /\ (ev_f7 = 70)) \/ ((ev_f5 = 71) /\ (ev_f7 = 71)) \/ ((ev_f5 = 72) /\ (ev_f7 = 72)) \/ ((ev_f5 = 73) /\ (ev_f7 = 73)) \/ ((ev_f5 = 74) /\ (ev_f7 = 74)) \/ ((ev_f5 = 75) /\ (ev_f7 = 75)) \/ ((ev_f5 = 76) /\ (ev_f7 = 76)) \/ ((ev_f5 = 77) /\ (ev_f7 = 77)) \/ ((ev_f5 = 78) /\ (ev_f7 = 78)) \/ ((ev_f5 = 79) /\ (ev_f7 = 79)) \/ ((ev_f5 = 80) /\ (ev_f7 = 80)) \/ ((ev_f5 = 81) /\ (ev_f7 = 81)) \/ ((ev_f5 = 82) /\ (ev_f7 = 82)) \/ ((ev_f5 = 83) /\ (ev_f7 = 83)) \/ ((ev_f5 = 84) /\ (ev_f7 = 84)) \/ ((ev_f5 = 85) /\ (ev_f7 = 85)) \/ ((ev_f5 = 86) /\ (ev_f7 = 86)) \/ ((ev_f5 = 87) /\ (ev_f7 = 87)) \/ ((ev_f5 = 88) /\ (ev_f7 = 88)) \/ ((ev_f5 = 89) /\ (ev_f7 = 89)) \/ ((ev_f5 = 90) /\ (ev_f7 = 90)) \/ ((ev_f5 = 91) /\ (ev_f7 = 91))) /\ ~(((ev_f6 = 62) /\ (ev_f7 = 62)) \/ ((ev_f6 = 63) /\ (ev_f7 = 63)) \/ ((ev_f6 = 64) /\ (ev_f7 = 64)) \/ ((ev_f6 = 65) /\ (ev_f7 = 65)) \/ ((ev_f6 = 66) /\ (ev_f7 = 66)) \/ ((ev_f6 = 67) /\ (ev_f7 = 67)) \/ ((ev_f6 = 68) /\ (ev_f7 = 68)) \/ ((ev_f6 = 69) /\ (ev_f7 = 69)) \/ ((ev_f6 = 70) /\ (ev_f7 = 70)) \/ ((ev_f6 = 71) /\ (ev_f7 = 71)) \/ ((ev_f6 = 72) /\ (ev_f7 = 72)) \/ ((ev_f6 = 73) /\ (ev_f7 = 73)) \/ ((ev_f6 = 74) /\ (ev_f7 = 74)) \/ ((ev_f6 = 75) /\ (ev_f7 = 75)) \/ ((ev_f6 = 76) /\ (ev_f7 = 76)) \/ ((ev_f6 = 77) /\ (ev_f7 = 77)) \/ ((ev_f6 = 78) /\ (ev_f7 = 78)) \/ ((ev_f6 = 79) /\ (ev_f7 = 79)) \/ ((ev_f6 = 80) /\ (ev_f7 = 80)) \/ ((ev_f6 = 81) /\ (ev_f7 = 81)) \/ ((ev_f6 = 82) /\ (ev_f7 = 82)) \/ ((ev_f6 = 83) /\ (ev_f7 = 83)) \/ ((ev_f6 = 84) /\ (ev_f7 = 84)) \/ ((ev_f6 = 85) /\ (ev_f7 = 85)) \/ ((ev_f6 = 86) /\ (ev_f7 = 86)) \/ ((ev_f6 = 87) /\ (ev_f7 = 87)) \/ ((ev_f6 = 88) /\ (ev_f7 = 88)) \/ ((ev_f6 = 89) /\ (ev_f7 = 89)) \/ ((ev_f6 = 90) /\ (ev_f7 = 90)) \/ ((ev_f6 = 91) /\ (ev_f7 = 91))) /\ ~(RemoveConflicts /\ ((ev_k6_4 /\ ev_x7_4 /\ ((((ev_f7 = 62) \/ (ev_f7 = 63) \/ (ev_f7 = 64) \/ (ev_f7 = 65) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 70) \/ (ev_f7 = 71) \/ (ev_f7 = 72) \/ (ev_f7 = 73) \/ (ev_f7 = 74) \/ (ev_f7 = 75) \/ (ev_f7 = 76) \/ (ev_f7 = 77) \/ (ev_f7 = 78) \/ (ev_f7 = 79) \/ (ev_f7 = 80) \/ (ev_f7 = 81) \/ (ev_f7 = 82) \/ (ev_f7 = 83) \/ (ev_f7 = 84) \/ (ev_f7 = 85) \/ (ev_f7 = 86) \/ (ev_f7 = 87) \/ (ev_f7 = 88) \/ (ev_f7 = 89) \/ (ev_f7 = 90) \/ (ev_f7 = 91)) /\ ((ev_f4 = 62) \/ (ev_f4 = 63) \/ (ev_f4 = 64) \/ (ev_f4 = 65) \/ (ev_f4 = 66) \/ (ev_f4 = 67) \/ (ev_f4 = 68) \/ (ev_f4 = 69) \/ (ev_f4 = 70) \/ (ev_f4 = 71) \/ (ev_f4 = 72) \/ (ev_f4 = 73) \/ (ev_f4 = 74) \/ (ev_f4 = 75) \/ (ev_f4 = 76) \/ (ev_f4 = 77) \/ (ev_f4 = 78) \/ (ev_f4 = 79) \/ (ev_f4 = 80) \/ (ev_f4 = 81) \/ (ev_f4 = 82) \/ (ev_f4 = 83) \/ (ev_f4 = 84) \/ (ev_f4 = 85) \/ (ev_f4 = 86) \/ (ev_f4 = 87) \/ (ev_f4 = 88) \/ (ev_f4 = 89) \/ (ev_f4 = 90) \/ (ev_f4 = 91))) \/ (((ev_f7 = 62) \/ (ev_f7 = 63) \/ (ev_f7 = 64) \/ (ev_f7 = 65) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 70) \/ (ev_f7 = 71) \/ (ev_f7 = 72) \/ (ev_f7 = 73) \/ (ev_f7 = 74) \/ (ev_f7 = 75) \/ (ev_f7 = 76) \/ (ev_f7 = 77) \/ (ev_f7 = 78) \/ (ev_f7 = 79) \/ (ev_f7 = 80) \/ (ev_f7 = 81) \/ (ev_f7 = 82) \/ (ev_f7 = 83) \/ (ev_f7 = 84) \/ (ev_f7 = 85) \/ (ev_f7 = 86) \/ (ev_f7 = 87) \/ (ev_f7 = 88) \/ (ev_f7 = 89) \/ (ev_f7 = 90) \/ (ev_f7 = 91)) /\ ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99))) \/ (((ev_f7 = 105) \/ (ev_f7 = 106) \/ (ev_f7 = 107) \/ (ev_f7 = 108) \/ (ev_f7 = 109) \/ (ev_f7 = 110) \/ (ev_f7 = 111) \/ (ev_f7 = 112) \/ (ev_f7 = 113)) /\ ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99))))) \/ (ev_k6_5 /\ ev_x7_5 /\ ((((ev_f7 = 62) \/ (ev_f7 = 63) \/ (ev_f7 = 64) \/ (ev_f7 = 65) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 70) \/ (ev_f7 = 71) \/ (ev_f7 = 72) \/ (ev_f7 = 73) \/ (ev_f7 = 74) \/ (ev_f7 = 75) \/ (ev_f7 = 76) \/ (ev_f7 = 77) \/ (ev_f7 = 78) \/ (ev_f7 = 79) \/ (ev_f7 = 80) \/ (ev_f7 = 81) \/ (ev_f7 = 82) \/ (ev_f7 = 83) \/ (ev_f7 = 84) \/ (ev_f7 = 85) \/ (ev_f7 = 86) \/ (ev_f7 = 87) \/ (ev_f7 = 88) \/ (ev_f7 = 89) \/ (ev_f7 = 90) \/ (ev_f7 = 91)) /\ ((ev_f5 = 62) \/ (ev_f5 = 63) \/ (ev_f5 = 64) \/ (ev_f5 = 65) \/ (ev_f5 = 66) \/ (ev_f5 = 67) \/ (ev_f5 = 68) \/ (ev_f5 = 69) \/ (ev_f5 = 70) \/ (ev_f5 = 71) \/ (ev_f5 = 72) \/ (ev_f5 = 73) \/ (ev_f5 = 74) \/ (ev_f5 = 75) \/ (ev_f5 = 76) \/ (ev_f5 = 77) \/ (ev_f5 = 78) \/ (ev_f5 = 79) \/ (ev_f5 = 80) \/ (ev_f5 = 81) \/ (ev_f5 = 82) \/ (ev_f5 = 83) \/ (ev_f5 = 84) \/ (ev_f5 = 85) \/ (ev_f5 = 86) \/ (ev_f5 = 87) \/ (ev_f5 = 88) \/ (ev_f5 = 89) \/ (ev_f5 = 90) \/ (ev_f5 = 91))) \/ (((ev_f7 = 62) \/ (ev_f7 = 63) \/ (ev_f7 = 64) \/ (ev_f7 = 65) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 70) \/ (ev_f7 = 71) \/ (ev_f7 = 72) \/ (ev_f7 = 73) \/ (ev_f7 = 74) \/ (ev_f7 = 75) \/ (ev_f7 = 76) \/ (ev_f7 = 77) \/ (ev_f7 = 78) \/ (ev_f7 = 79) \/ (ev_f7 = 80) \/ (ev_f7 = 81) \/ (ev_f7 = 82) \/ (ev_f7 = 83) \/ (ev_f7 = 84) \/ (ev_f7 = 85) \/ (ev_f7 = 86) \/ (ev_f7 = 87) \/ (ev_f7 = 88) \/ (ev_f7 = 89) \/ (ev_f7 = 90) \/ (ev_f7 = 91)) /\ ((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102))) \/ (((ev_f7 = 105) \/ (ev_f7 = 106) \/ (ev_f7 = 107) \/ (ev_f7 = 108) \/ (ev_f7 = 109) \/ (ev_f7 = 110) \/ (ev_f7 = 111) \/ (ev_f7 = 112) \/ (ev_f7 = 113)) /\ ((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102))))) \/ (ev_k6_6 /\ ev_x7_6 /\ ((((ev_f7 = 62) \/ (ev_f7 = 63) \/ (ev_f7 = 64) \/ (ev_f7 = 65) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 70) \/ (ev_f7 = 71) \/ (ev_f7 = 72) \/ (ev_f7 = 73) \/ (ev_f7 = 74) \/ (ev_f7 = 75) \/ (ev_f7 = 76) \/ (ev_f7 = 77) \/ (ev_f7 = 78) \/ (ev_f7 = 79) \/ (ev_f7 = 80) \/ (ev_f7 = 81) \/ (ev_f7 = 82) \/ (ev_f7 = 83) \/ (ev_f7 = 84) \/ (ev_f7 = 85) \/ (ev_f7 = 86) \/ (ev_f7 = 87) \/ (ev_f7 = 88) \/ (ev_f7 = 89) \/ (ev_f7 = 90) \/ (ev_f7 = 91)) /\ ((ev_f6 = 62) \/ (ev_f6 = 63) \/ (ev_f6 = 64) \/ (ev_f6 = 65) \/ (ev_f6 = 66) \/ (ev_f6 = 67) \/ (ev_f6 = 68) \/ (ev_f6 = 69) \/ (ev_f6 = 70) \/ (ev_f6 = 71) \/ (ev_f6 = 72) \/ (ev_f6 = 73) \/ (ev_f6 = 74) \/ (ev_f6 = 75) \/ (ev_f6 = 76) \/ (ev_f6 = 77) \/ (ev_f6 = 78) \/ (ev_f6 = 79) \/ (ev_f6 = 80) \/ (ev_f6 = 81) \/ (ev_f6 = 82) \/ (ev_f6 = 83) \/ (ev_f6 = 84) \/ (ev_f6 = 85) \/ (ev_f6 = 86) \/ (ev_f6 = 87) \/ (ev_f6 = 88) \/ (ev_f6 = 89) \/ (ev_f6 = 90) \/ (ev_f6 = 91))) \/ (((ev_f7 = 62) \/ (ev_f7 = 63) \/ (ev_f7 = 64) \/ (ev_f7 = 65) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 70) \/ (ev_f7 = 71) \/ (ev_f7 = 72) \/ (ev_f7 = 73) \/ (ev_f7 = 74) \/ (ev_f7 = 75) \/ (ev_f7 = 76) \/ (ev_f7 = 77) \/ (ev_f7 = 78) \/ (ev_f7 = 79) \/ (ev_f7 = 80) \/ (ev_f7 = 81) \/ (ev_f7 = 82) \/ (ev_f7 = 83) \/ (ev_f7 = 84) \/ (ev_f7 = 85) \/ (ev_f7 = 86) \/ (ev_f7 = 87) \/ (ev_f7 = 88) \/ (ev_f7 = 89) \/ (ev_f7 = 90) \/ (ev_f7 = 91)) /\ ((ev_f6 = 103) \/ (ev_f6 = 104))) \/ (((ev_f7 = 105) \/ (ev_f7 = 106) \/ (ev_f7 = 107) \/ (ev_f7 = 108) \/ (ev_f7 = 109) \/ (ev_f7 = 110) \/ (ev_f7 = 111) \/ (ev_f7 = 112) \/ (ev_f7 = 113)) /\ ((ev_f6 = 103) \/ (ev_f6 = 104))))))))
        ev_k7_4 == (ev_k6_4 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_4))
        ev_k7_5 == (ev_k6_5 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_5))
        ev_k7_6 == (ev_k6_6 /\ ~(RemoveConflicts /\ ev_k7_7 /\ ev_x7_6))
        ev_x8_4 == (ev_d8_5 /\ ev_d4_5 /\ ev_b5)
        ev_x8_5 == (ev_d8_5 /\ ev_d5_5 /\ ev_b5)
        ev_x8_6 == (ev_d8_5 /\ ev_d6_5 /\ ev_b5)
        ev_x8_7 == (ev_d8_5 /\ ev_d7_5 /\ ev_b5)
        ev_k8_8 == (((ev_f8 = 114) \/ (ev_f8 = 115) \/ (ev_f8 = 116) \/ (ev_f8 = 117) \/ (ev_f8 = 118) \/ (ev_f8 = 119) \/ (ev_f8 = 120) \/ (ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ~(((ev_f4 = 62) /\ (ev_f8 = 62)) \/ ((ev_f4 = 63) /\ (ev_f8 = 63)) \/ ((ev_f4 = 64) /\ (ev_f8 = 64)) \/ ((ev_f4 = 65) /\ (ev_f8 = 65)) \/ ((ev_f4 = 66) /\ (ev_f8 = 66)) \/ ((ev_f4 = 67) /\ (ev_f8 = 67)) \/ ((ev_f4 = 68) /\ (ev_f8 = 68)) \/ ((ev_f4 = 69) /\ (ev_f8 = 69)) \/ ((ev_f4 = 70) /\ (ev_f8 = 70)) \/ ((ev_f4 = 71) /\ (ev_f8 = 71)) \/ ((ev_f4 = 72) /\ (ev_f8 = 72)) \/ ((ev_f4 = 73) /\ (ev_f8 = 73)) \/ ((ev_f4 = 74) /\ (ev_f8 = 74)) \/ ((ev_f4 = 75) /\ (ev_f8 = 75)) \/ ((ev_f4 = 76) /\ (ev_f8 = 76)) \/ ((ev_f4 = 77) /\ (ev_f8 = 77)) \/ ((ev_f4 = 78) /\ (ev_f8 = 78)) \/ ((ev_f4 = 79) /\ (ev_f8 = 79)) \/ ((ev_f4 = 80) /\ (ev_f8 = 80)) \/ ((ev_f4 = 81) /\ (ev_f8 = 81)) \/ ((ev_f4 = 82) /\ (ev_f8 = 82)) \/ ((ev_f4 = 83) /\ (ev_f8 = 83)) \/ ((ev_f4 = 84) /\ (ev_f8 = 84)) \/ ((ev_f4 = 85) /\ (ev_f8 = 85)) \/ ((ev_f4 = 86) /\ (ev_f8 = 86)) \/ ((ev_f4 = 87) /\ (ev_f8 = 87)) \/ ((ev_f4 = 88) /\ (ev_f8 = 88)) \/ ((ev_f4 = 89) /\ (ev_f8 = 89)) \/ ((ev_f4 = 90) /\ (ev_f8 = 90)) \/ ((ev_f4 = 91) /\ (ev_f8 = 91))) /\ ~(((ev_f5 = 62) /\ (ev_f8 = 62)) \/ ((ev_f5 = 63) /\ (ev_f8 = 63)) \/ ((ev_f5 = 64) /\ (ev_f8 = 64)) \/ ((ev_f5 = 65) /\ (ev_f8 = 65)) \/ ((ev_f5 = 66) /\ (ev_f8 = 66)) \/ ((ev_f5 = 67) /\ (ev_f8 = 67)) \/ ((ev_f5 = 68) /\ (ev_f8 = 68)) \/ ((ev_f5 = 69) /\ (ev_f8 = 69)) \/ ((ev_f5 = 70) /\ (ev_f8 = 70)) \/ ((ev_f5 = 71) /\ (ev_f8 = 71)) \/ ((ev_f5 = 72) /\ (ev_f8 = 72)) \/ ((ev_f5 = 73) /\ (ev_f8 = 73)) \/ ((ev_f5 = 74) /\ (ev_f8 = 74)) \/ ((ev_f5 = 75) /\ (ev_f8 = 75)) \/ ((ev_f5 = 76) /\ (ev_f8 = 76)) \/ ((ev_f5 = 77) /\ (ev_f8 = 77)) \/ ((ev_f5 = 78) /\ (ev_f8 = 78)) \/ ((ev_f5 = 79) /\ (ev_f8 = 79)) \/ ((ev_f5 = 80) /\ (ev_f8 = 80)) \/ ((ev_f5 = 81) /\ (ev_f8 = 81)) \/ ((ev_f5 = 82) /\ (ev_f8 = 82)) \/ ((ev_f5 = 83) /\ (ev_f8 = 83)) \/ ((ev_f5 = 84) /\ (ev_f8 = 84)) \/ ((ev_f5 = 85) /\ (ev_f8 = 85)) \/ ((ev_f5 = 86) /\ (ev_f8 = 86)) \/ ((ev_f5 = 87) /\ (ev_f8 = 87)) \/ ((ev_f5 = 88) /\ (ev_f8 = 88)) \/ ((ev_f5 = 89) /\ (ev_f8 = 89)) \/ ((ev_f5 = 90) /\ (ev_f8 = 90)) \/ ((ev_f5 = 91) /\ (ev_f8 = 91))) /\ ~(((ev_f6 = 62) /\ (ev_f8 = 62)) \/ ((ev_f6 = 63) /\ (ev_f8 = 63)) \/ ((ev_f6 = 64) /\ (ev_f8 = 64)) \/ ((ev_f6 = 65) /\ (ev_f8 = 65)) \/ ((ev_f6 = 66) /\ (ev_f8 = 66)) \/ ((ev_f6 = 67) /\ (ev_f8 = 67)) \/ ((ev_f6 = 68) /\ (ev_f8 = 68)) \/ ((ev_f6 = 69) /\ (ev_f8 = 69)) \/ ((ev_f6 = 70) /\ (ev_f8 = 70)) \/ ((ev_f6 = 71) /\ (ev_f8 = 71)) \/ ((ev_f6 = 72) /\ (ev_f8 = 72)) \/ ((ev_f6 = 73) /\ (ev_f8 = 73)) \/ ((ev_f6 = 74) /\ (ev_f8 = 74)) \/ ((ev_f6 = 75) /\ (ev_f8 = 75)) \/ ((ev_f6 = 76) /\ (ev_f8 = 76)) \/ ((ev_f6 = 77) /\ (ev_f8 = 77)) \/ ((ev_f6 = 78) /\ (ev_f8 = 78)) \/ ((ev_f6 = 79) /\ (ev_f8 = 79)) \/ ((ev_f6 = 80) /\ (ev_f8 = 80)) \/ ((ev_f6 = 81) /\ (ev_f8 = 81)) \/ ((ev_f6 = 82) /\ (ev_f8 = 82)) \/ ((ev_f6 = 83) /\ (ev_f8 = 83)) \/ ((ev_f6 = 84) /\ (ev_f8 = 84)) \/ ((ev_f6 = 85) /\ (ev_f8 = 85)) \/ ((ev_f6 = 86) /\ (ev_f8 = 86)) \/ ((ev_f6 = 87) /\ (ev_f8 = 87)) \/ ((ev_f6 = 88) /\ (ev_f8 = 88)) \/ ((ev_f6 = 89) /\ (ev_f8 = 89)) \/ ((ev_f6 = 90) /\ (ev_f8 = 90)) \/ ((ev_f6 = 91) /\ (ev_f8 = 91))) /\ ~(((ev_f7 = 62) /\ (ev_f8 = 62)) \/ ((ev_f7 = 63) /\ (ev_f8 = 63)) \/ ((ev_f7 = 64) /\ (ev_f8 = 64)) \/ ((ev_f7 = 65) /\ (ev_f8 = 65)) \/ ((ev_f7 = 66) /\ (ev_f8 = 66)) \/ ((ev_f7 = 67) /\ (ev_f8 = 67)) \/ ((ev_f7 = 68) /\ (ev_f8 = 68)) \/ ((ev_f7 = 69) /\ (ev_f8 = 69)) \/ ((ev_f7 = 70) /\ (ev_f8 = 70)) \/ ((ev_f7 = 71) /\ (ev_f8 = 71)) \/ ((ev_f7 = 72) /\ (ev_f8 = 72)) \/ ((ev_f7 = 73) /\ (ev_f8 = 73)) \/ ((ev_f7 = 74) /\ (ev_f8 = 74)) \/ ((ev_f7 = 75) /\ (ev_f8 = 75)) \/ ((ev_f7 = 76) /\ (ev_f8 = 76)) \/ ((ev_f7 = 77) /\ (ev_f8 = 77)) \/ ((ev_f7 = 78) /\ (ev_f8 = 78)) \/ ((ev_f7 = 79) /\ (ev_f8 = 79)) \/ ((ev_f7 = 80) /\ (ev_f8 = 80)) \/ ((ev_f7 = 81) /\ (ev_f8 = 81)) \/ ((ev_f7 = 82) /\ (ev_f8 = 82)) \/ ((ev_f7 = 83) /\ (ev_f8 = 83)) \/ ((ev_f7 = 84) /\ (ev_f8 = 84)) \/ ((ev_f7 = 85) /\ (ev_f8 = 85)) \/ ((ev_f7 = 86) /\ (ev_f8 = 86)) \/ ((ev_f7 = 87) /\ (ev_f8 = 87)) \/ ((ev_f7 = 88) /\ (ev_f8 = 88)) \/ ((ev_f7 = 89) /\ (ev_f8 = 89)) \/ ((ev_f7 = 90) /\ (ev_f8 = 90)) \/ ((ev_f7 = 91) /\ (ev_f8 = 91))) /\ ~(RemoveConflicts /\ ((ev_k7_4 /\ ev_x8_4 /\ ((((ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ((ev_f4 = 62) \/ (ev_f4 = 63) \/ (ev_f4 = 64) \/ (ev_f4 = 65) \/ (ev_f4 = 66) \/ (ev_f4 = 67) \/ (ev_f4 = 68) \/ (ev_f4 = 69) \/ (ev_f4 = 70) \/ (ev_f4 = 71) \/ (ev_f4 = 72) \/ (ev_f4 = 73) \/ (ev_f4 = 74) \/ (ev_f4 = 75) \/ (ev_f4 = 76) \/ (ev_f4 = 77) \/ (ev_f4 = 78) \/ (ev_f4 = 79) \/ (ev_f4 = 80) \/ (ev_f4 = 81) \/ (ev_f4 = 82) \/ (ev_f4 = 83) \/ (ev_f4 = 84) \/ (ev_f4 = 85) \/ (ev_f4 = 86) \/ (ev_f4 = 87) \/ (ev_f4 = 88) \/ (ev_f4 = 89) \/ (ev_f4 = 90) \/ (ev_f4 = 91))) \/ (((ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99))) \/ (((ev_f8 = 114) \/ (ev_f8 = 115) \/ (ev_f8 = 116) \/ (ev_f8 = 117) \/ (ev_f8 = 118) \/ (ev_f8 = 119) \/ (ev_f8 = 120)) /\ ((ev_f4 = 92) \/ (ev_f4 = 93) \/ (ev_f4 = 94) \/ (ev_f4 = 95) \/ (ev_f4 = 96) \/ (ev_f4 = 97) \/ (ev_f4 = 98) \/ (ev_f4 = 99))))) \/ (ev_k7_5 /\ ev_x8_5 /\ ((((ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ((ev_f5 = 62) \/ (ev_f5 = 63) \/ (ev_f5 = 64) \/ (ev_f5 = 65) \/ (ev_f5 = 66) \/ (ev_f5 = 67) \/ (ev_f5 = 68) \/ (ev_f5 = 69) \/ (ev_f5 = 70) \/ (ev_f5 = 71) \/ (ev_f5 = 72) \/ (ev_f5 = 73) \/ (ev_f5 = 74) \/ (ev_f5 = 75) \/ (ev_f5 = 76) \/ (ev_f5 = 77) \/ (ev_f5 = 78) \/ (ev_f5 = 79) \/ (ev_f5 = 80) \/ (ev_f5 = 81) \/ (ev_f5 = 82) \/ (ev_f5 = 83) \/ (ev_f5 = 84) \/ (ev_f5 = 85) \/ (ev_f5 = 86) \/ (ev_f5 = 87) \/ (ev_f5 = 88) \/ (ev_f5 = 89) \/ (ev_f5 = 90) \/ (ev_f5 = 91))) \/ (((ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102))) \/ (((ev_f8 = 114) \/ (ev_f8 = 115) \/ (ev_f8 = 116) \/ (ev_f8 = 117) \/ (ev_f8 = 118) \/ (ev_f8 = 119) \/ (ev_f8 = 120)) /\ ((ev_f5 = 100) \/ (ev_f5 = 101) \/ (ev_f5 = 102))))) \/ (ev_k7_6 /\ ev_x8_6 /\ ((((ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ((ev_f6 = 62) \/ (ev_f6 = 63) \/ (ev_f6 = 64) \/ (ev_f6 = 65) \/ (ev_f6 = 66) \/ (ev_f6 = 67) \/ (ev_f6 = 68) \/ (ev_f6 = 69) \/ (ev_f6 = 70) \/ (ev_f6 = 71) \/ (ev_f6 = 72) \/ (ev_f6 = 73) \/ (ev_f6 = 74) \/ (ev_f6 = 75) \/ (ev_f6 = 76) \/ (ev_f6 = 77) \/ (ev_f6 = 78) \/ (ev_f6 = 79) \/ (ev_f6 = 80) \/ (ev_f6 = 81) \/ (ev_f6 = 82) \/ (ev_f6 = 83) \/ (ev_f6 = 84) \/ (ev_f6 = 85) \/ (ev_f6 = 86) \/ (ev_f6 = 87) \/ (ev_f6 = 88) \/ (ev_f6 = 89) \/ (ev_f6 = 90) \/ (ev_f6 = 91))) \/ (((ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ((ev_f6 = 103) \/ (ev_f6 = 104))) \/ (((ev_f8 = 114) \/ (ev_f8 = 115) \/ (ev_f8 = 116) \/ (ev_f8 = 117) \/ (ev_f8 = 118) \/ (ev_f8 = 119) \/ (ev_f8 = 120)) /\ ((ev_f6 = 103) \/ (ev_f6 = 104))))) \/ (ev_k7_7 /\ ev_x8_7 /\ ((((ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ((ev_f7 = 62) \/ (ev_f7 = 63) \/ (ev_f7 = 64) \/ (ev_f7 = 65) \/ (ev_f7 = 66) \/ (ev_f7 = 67) \/ (ev_f7 = 68) \/ (ev_f7 = 69) \/ (ev_f7 = 70) \/ (ev_f7 = 71) \/ (ev_f7 = 72) \/ (ev_f7 = 73) \/ (ev_f7 = 74) \/ (ev_f7 = 75) \/ (ev_f7 = 76) \/ (ev_f7 = 77) \/ (ev_f7 = 78) \/ (ev_f7 = 79) \/ (ev_f7 = 80) \/ (ev_f7 = 81) \/ (ev_f7 = 82) \/ (ev_f7 = 83) \/ (ev_f7 = 84) \/ (ev_f7 = 85) \/ (ev_f7 = 86) \/ (ev_f7 = 87) \/ (ev_f7 = 88) \/ (ev_f7 = 89) \/ (ev_f7 = 90) \/ (ev_f7 = 91))) \/ (((ev_f8 = 62) \/ (ev_f8 = 63) \/ (ev_f8 = 64) \/ (ev_f8 = 65) \/ (ev_f8 = 66) \/ (ev_f8 = 67) \/ (ev_f8 = 68) \/ (ev_f8 = 69) \/ (ev_f8 = 70) \/ (ev_f8 = 71) \/ (ev_f8 = 72) \/ (ev_f8 = 73) \/ (ev_f8 = 74) \/ (ev_f8 = 75) \/ (ev_f8 = 76) \/ (ev_f8 = 77) \/ (ev_f8 = 78) \/ (ev_f8 = 79) \/ (ev_f8 = 80) \/ (ev_f8 = 81) \/ (ev_f8 = 82) \/ (ev_f8 = 83) \/ (ev_f8 = 84) \/ (ev_f8 = 85) \/ (ev_f8 = 86) \/ (ev_f8 = 87) \/ (ev_f8 = 88) \/ (ev_f8 = 89) \/ (ev_f8 = 90) \/ (ev_f8 = 91)) /\ ((ev_f7 = 105) \/ (ev_f7 = 106) \/ (ev_f7 = 107) \/ (ev_f7 = 108) \/ (ev_f7 = 109) \/ (ev_f7 = 110) \/ (ev_f7 = 111) \/ (ev_f7 = 112) \/ (ev_f7 = 113))) \/ (((ev_f8 = 114) \/ (ev_f8 = 115) \/ (ev_f8 = 116) \/ (ev_f8 = 117) \/ (ev_f8 = 118) \/ (ev_f8 = 119) \/ (ev_f8 = 120)) /\ ((ev_f7 = 105) \/ (ev_f7 = 106) \/ (ev_f7 = 107) \/ (ev_f7 = 108) \/ (ev_f7 = 109) \/ (ev_f7 = 110) \/ (ev_f7 = 111) \/ (ev_f7 = 112) \/ (ev_f7 = 113))))))))
        ev_k8_4 == (ev_k7_4 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_4))
        ev_k8_5 == (ev_k7_5 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_5))
        ev_k8_6 == (ev_k7_6 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_6))
        ev_k8_7 == (ev_k7_7 /\ ~(RemoveConflicts /\ ev_k8_8 /\ ev_x8_7))
    IN  [pick |-> <<(IF ev_k3_1 THEN ev_f1 ELSE 0), (IF ev_k3_2 THEN ev_f2 ELSE 0), (IF ev_k3_3 THEN ev_f3 ELSE 0), (IF ev_k8_4 THEN ev_f4 ELSE 0), (IF ev_k8_5 THEN ev_f5 ELSE 0), (IF ev_k8_6 THEN ev_f6 ELSE 0), (IF ev_k8_7 THEN ev_f7 ELSE 0), (IF ev_k8_8 THEN ev_f8 ELSE 0)>>, raise |-> (IF (m.conf.s_None /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c6.raise ELSE <<>>) \o (IF (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c7.raise ELSE <<>>) \o (IF (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c8.raise ELSE <<>>) \o (IF (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c9.raise ELSE <<>>) \o (IF (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c9.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c10.raise ELSE <<>>) \o (IF (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c9.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c10.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c11.raise ELSE <<>>) \o (IF (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c9.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c10.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c11.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c12.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c14.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c15.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c16.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c17.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c18.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c19.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c20.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c21.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c22.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c23.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c24.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c25.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c26.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c28.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c29.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c30.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c30.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c31.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c30.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c31.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c32.raise ELSE <<>>) \o (IF (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c30.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c31.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c32.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c33.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c38.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c39.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c40.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c41.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c42.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c43.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c44.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c45.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c46.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c47.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c48.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c49.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"})) THEN ev_c50.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c52.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c53.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c54.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c54.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c55.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c54.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c55.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c56.raise ELSE <<>>) \o (IF (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c54.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c55.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c56.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"})) THEN ev_c57.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ (VariantTag(e) \in {"Ev_known_2eformer"})) THEN ev_c93.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ (VariantTag(e) \in {"Ev_former_2eover"})) THEN ev_c94.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c95.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c96.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c97.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c98.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"})) THEN ev_c68.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"})) THEN ev_c73.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c76.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c77.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c78.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"})) THEN ev_c80.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c82.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"})) THEN ev_c84.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c89.raise ELSE <<>>) \o (IF (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c90.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c101.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ (VariantTag(e) \in {"Ev_window_2eover"})) THEN ev_c102.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"})) THEN ev_c68.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"})) THEN ev_c73.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c76.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c77.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c78.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"})) THEN ev_c80.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c82.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"})) THEN ev_c84.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c89.raise ELSE <<>>) \o (IF (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c90.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ (VariantTag(e) \in {"Ev_ask_2edue"})) THEN ev_c103.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ (VariantTag(e) \in {"Ev_beat_2eover"})) THEN ev_c104.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"})) THEN ev_c68.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"})) THEN ev_c73.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c76.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c77.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c78.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"})) THEN ev_c80.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c82.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"})) THEN ev_c84.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c89.raise ELSE <<>>) \o (IF (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c90.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c106.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c107.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c108.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c109.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c110.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c111.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ (VariantTag(e) \in {"Ev_window_2eover"})) THEN ev_c112.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ (VariantTag(e) \in {"Ev_window_2eover"})) THEN ev_c113.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"})) THEN ev_c68.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"})) THEN ev_c73.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c76.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c77.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c78.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"})) THEN ev_c80.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c82.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"})) THEN ev_c84.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c89.raise ELSE <<>>) \o (IF (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c90.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c114.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c115.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c116.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c117.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c119.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c120.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"})) THEN ev_c68.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"})) THEN ev_c73.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c76.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c77.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"})) THEN ev_c78.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"})) THEN ev_c80.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"})) THEN ev_c82.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"})) THEN ev_c84.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c89.raise ELSE <<>>) \o (IF (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"})) THEN ev_c90.raise ELSE <<>>), cut |-> ((m.conf.s_None /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.cut) \/ (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.cut) \/ (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.cut) \/ (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c9.cut) \/ (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c9.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c10.cut) \/ (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c9.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c10.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c11.cut) \/ (m.conf.s_None /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c6.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c7.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c8.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c9.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c10.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c11.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c12.cut) \/ (m.conf.s_Here /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c30.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c30.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c31.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c30.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c31.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c32.cut) \/ (m.conf.s_Here /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c14.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c15.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c16.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c17.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c18.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c19.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c20.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c21.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c22.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c23.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c24.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c25.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c26.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c28.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c29.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c30.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c31.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c32.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c33.cut) \/ (m.conf.s_Doubt /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ (VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c54.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c54.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c55.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c54.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c55.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c56.cut) \/ (m.conf.s_Doubt /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c38.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c39.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c40.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c41.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c42.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c43.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c44.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c45.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c46.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c47.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c48.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c49.holds) /\ ~((VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ev_c50.holds) /\ ~(VariantTag(e) \in {"Ev_node_2ejoin"}) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c52.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c53.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c54.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c55.holds) /\ ~((VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c56.holds) /\ (VariantTag(e) \in {"Ev_node_2eframe"}) /\ ev_c57.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ (VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ (VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.cut) \/ (m.conf.s_Right /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~((VariantTag(e) \in {"Ev_known_2eformer"}) /\ ev_c93.holds) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c94.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c95.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c96.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c97.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c98.holds) /\ ~(VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ (VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.cut) \/ (m.conf.s_Awaited /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c101.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c102.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.cut) \/ (m.conf.s_ToAsk /\ (VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ (VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.cut) \/ (m.conf.s_ToAsk /\ ~((VariantTag(e) \in {"Ev_ask_2edue"}) /\ ev_c103.holds) /\ ~((VariantTag(e) \in {"Ev_beat_2eover"}) /\ ev_c104.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ (VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ (VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.cut) \/ (m.conf.s_Waiting /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c106.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c107.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c108.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c109.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c110.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c111.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c112.holds) /\ ~((VariantTag(e) \in {"Ev_window_2eover"}) /\ ev_c113.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.cut) \/ (m.conf.s_NoWay /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ (VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ (VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ (VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ (VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ (VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ (VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.cut) \/ (m.conf.s_NoWay /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c114.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c115.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c116.holds) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c117.holds) /\ ~(VariantTag(e) \in {"Ev_beat_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c119.holds) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c120.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eback"}) /\ ~(VariantTag(e) \in {"Ev_known_2emet"}) /\ ~(VariantTag(e) \in {"Ev_known_2estood"}) /\ ~(VariantTag(e) \in {"Ev_known_2eawaited"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunknown"}) /\ ~(VariantTag(e) \in {"Ev_known_2eunproved"}) /\ ~((VariantTag(e) \in {"Ev_known_2eother"}) /\ ev_c68.holds) /\ ~(VariantTag(e) \in {"Ev_known_2eother"}) /\ ~(VariantTag(e) \in {"Ev_known_2eformer"}) /\ ~(VariantTag(e) \in {"Ev_known_2ehole"}) /\ ~(VariantTag(e) \in {"Ev_known_2eskipped"}) /\ ~((VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ev_c73.holds) /\ ~(VariantTag(e) \in {"Ev_known_2ejoined"}) /\ ~(VariantTag(e) \in {"Ev_known_2egone"}) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c76.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c77.holds) /\ ~((VariantTag(e) \in {"Ev_word_2etoken"}) /\ ev_c78.holds) /\ ~(VariantTag(e) \in {"Ev_word_2etoken"}) /\ ~((VariantTag(e) \in {"Ev_word_2eend"}) /\ ev_c80.holds) /\ ~(VariantTag(e) \in {"Ev_word_2eend"}) /\ ~((VariantTag(e) \in {"Ev_answer_2eend"}) /\ ev_c82.holds) /\ ~(VariantTag(e) \in {"Ev_answer_2eend"}) /\ ~((VariantTag(e) \in {"Ev_former_2eover"}) /\ ev_c84.holds) /\ ~(VariantTag(e) \in {"Ev_former_2eover"}) /\ ~(VariantTag(e) \in {"Ev_ask_2edue"}) /\ ~(VariantTag(e) \in {"Ev_window_2eover"}) /\ ~((VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c89.holds) /\ (VariantTag(e) \in {"Ev_tokens_2eheard"}) /\ ev_c90.cut))]

\* The selection takes a row.
\* @type: $fselection => Bool;
Fires(sel) == sel.pick[1] # 0 \/ sel.pick[2] # 0 \/ sel.pick[3] # 0 \/ sel.pick[4] # 0 \/ sel.pick[5] # 0 \/ sel.pick[6] # 0 \/ sel.pick[7] # 0 \/ sel.pick[8] # 0

\* The rows the selection takes, in the order taken.
\* @type: $fselection => Seq(Int);
Fired(sel) == (IF sel.pick[1] # 0 THEN <<sel.pick[1]>> ELSE <<>>) \o (IF sel.pick[2] # 0 THEN <<sel.pick[2]>> ELSE <<>>) \o (IF sel.pick[3] # 0 THEN <<sel.pick[3]>> ELSE <<>>) \o (IF sel.pick[4] # 0 THEN <<sel.pick[4]>> ELSE <<>>) \o (IF sel.pick[5] # 0 THEN <<sel.pick[5]>> ELSE <<>>) \o (IF sel.pick[6] # 0 THEN <<sel.pick[6]>> ELSE <<>>) \o (IF sel.pick[7] # 0 THEN <<sel.pick[7]>> ELSE <<>>) \o (IF sel.pick[8] # 0 THEN <<sel.pick[8]>> ELSE <<>>)

\* The stage ms_xr1 of Microstep.
\* @type: ($fmachine, Bool) => $fmachine;
Microstep_xr1(m, ms_ex10) ==
    IF ms_ex10 THEN [m EXCEPT !.conf.s_NoWay = IF ExitOneByOne THEN FALSE ELSE @] ELSE m

\* The stage ms_xr2 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr2(ms_ex9, ms_xr1) ==
    IF ms_ex9 THEN [ms_xr1 EXCEPT !.conf.s_Waiting = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr1

\* The stage ms_xr3 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr3(ms_ex8, ms_xr2) ==
    IF ms_ex8 THEN [ms_xr2 EXCEPT !.conf.s_ToAsk = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr2

\* The stage ms_xr4 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr4(ms_ex7, ms_xr3) ==
    IF ms_ex7 THEN [ms_xr3 EXCEPT !.conf.s_Awaited = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr3

\* The stage ms_xr5 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr5(ms_ex6, ms_xr4) ==
    IF ms_ex6 THEN [ms_xr4 EXCEPT !.conf.s_Right = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr4

\* The stage ms_xr6 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr6(ms_ex4, ms_xr5) ==
    IF ms_ex4 THEN [ms_xr5 EXCEPT !.conf.s_Doubt = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr5

\* The stage ms_xr7 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr7(ms_ex3, ms_xr6) ==
    IF ms_ex3 THEN [RunBlock("onexit Here", ms_xr6) EXCEPT !.conf.s_Here = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr6

\* The stage ms_xr8 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xr8(ms_ex2, ms_xr7) ==
    IF ms_ex2 THEN [ms_xr7 EXCEPT !.conf.s_None = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xr7

\* The stage ms_xo1 of Microstep.
\* @type: ($fmachine, Bool) => $fmachine;
Microstep_xo1(m, ms_ex2) ==
    IF ms_ex2 THEN [m EXCEPT !.conf.s_None = IF ExitOneByOne THEN FALSE ELSE @] ELSE m

\* The stage ms_xo2 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo2(ms_ex3, ms_xo1) ==
    IF ms_ex3 THEN [RunBlock("onexit Here", ms_xo1) EXCEPT !.conf.s_Here = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo1

\* The stage ms_xo3 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo3(ms_ex4, ms_xo2) ==
    IF ms_ex4 THEN [ms_xo2 EXCEPT !.conf.s_Doubt = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo2

\* The stage ms_xo4 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo4(ms_ex6, ms_xo3) ==
    IF ms_ex6 THEN [ms_xo3 EXCEPT !.conf.s_Right = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo3

\* The stage ms_xo5 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo5(ms_ex7, ms_xo4) ==
    IF ms_ex7 THEN [ms_xo4 EXCEPT !.conf.s_Awaited = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo4

\* The stage ms_xo6 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo6(ms_ex8, ms_xo5) ==
    IF ms_ex8 THEN [ms_xo5 EXCEPT !.conf.s_ToAsk = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo5

\* The stage ms_xo7 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo7(ms_ex9, ms_xo6) ==
    IF ms_ex9 THEN [ms_xo6 EXCEPT !.conf.s_Waiting = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo6

\* The stage ms_xo8 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_xo8(ms_ex10, ms_xo7) ==
    IF ms_ex10 THEN [ms_xo7 EXCEPT !.conf.s_NoWay = IF ExitOneByOne THEN FALSE ELSE @] ELSE ms_xo7

\* The stage ms_left of Microstep.
\* @type: (Bool, Bool, Bool, Bool, Bool, Bool, Bool, Bool, $fmachine) => $fmachine;
Microstep_left(ms_ex2, ms_ex3, ms_ex4, ms_ex6, ms_ex7, ms_ex8, ms_ex9, ms_ex10, ms_exited) ==
    [ms_exited EXCEPT !.conf.s_None = @ /\ ~ms_ex2, !.conf.s_Here = @ /\ ~ms_ex3, !.conf.s_Doubt = @ /\ ~ms_ex4, !.conf.s_Right = @ /\ ~ms_ex6, !.conf.s_Awaited = @ /\ ~ms_ex7, !.conf.s_ToAsk = @ /\ ~ms_ex8, !.conf.s_Waiting = @ /\ ~ms_ex9, !.conf.s_NoWay = @ /\ ~ms_ex10]

\* The stage ms_c1 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c1(sel, ms_left) ==
    IF sel.pick[1] = 1 THEN RunBlock("states.Life.transitions[0]", ms_left) ELSE (IF sel.pick[1] = 2 THEN RunBlock("states.Life.transitions[1]", ms_left) ELSE (IF sel.pick[1] = 3 THEN RunBlock("states.Life.transitions[2]", ms_left) ELSE (IF sel.pick[1] = 4 THEN RunBlock("states.Life.transitions[3]", ms_left) ELSE (IF sel.pick[1] = 5 THEN RunBlock("states.Life.transitions[4]", ms_left) ELSE (IF sel.pick[1] = 6 THEN RunBlock("states.None.transitions[0]", ms_left) ELSE (IF sel.pick[1] = 7 THEN RunBlock("states.None.transitions[1]", ms_left) ELSE (IF sel.pick[1] = 8 THEN RunBlock("states.None.transitions[2]", ms_left) ELSE (IF sel.pick[1] = 9 THEN RunBlock("states.None.transitions[3]", ms_left) ELSE (IF sel.pick[1] = 10 THEN RunBlock("states.None.transitions[4]", ms_left) ELSE (IF sel.pick[1] = 11 THEN RunBlock("states.None.transitions[5]", ms_left) ELSE (IF sel.pick[1] = 12 THEN RunBlock("states.None.transitions[6]", ms_left) ELSE (IF sel.pick[1] = 13 THEN RunBlock("states.None.transitions[7]", ms_left) ELSE ms_left))))))))))))

\* The stage ms_c2 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c2(sel, ms_c1) ==
    IF sel.pick[2] = 1 THEN RunBlock("states.Life.transitions[0]", ms_c1) ELSE (IF sel.pick[2] = 2 THEN RunBlock("states.Life.transitions[1]", ms_c1) ELSE (IF sel.pick[2] = 3 THEN RunBlock("states.Life.transitions[2]", ms_c1) ELSE (IF sel.pick[2] = 4 THEN RunBlock("states.Life.transitions[3]", ms_c1) ELSE (IF sel.pick[2] = 5 THEN RunBlock("states.Life.transitions[4]", ms_c1) ELSE (IF sel.pick[2] = 15 THEN RunBlock("states.Here.transitions[1]", ms_c1) ELSE (IF sel.pick[2] = 16 THEN RunBlock("states.Here.transitions[2]", ms_c1) ELSE (IF sel.pick[2] = 17 THEN RunBlock("states.Here.transitions[3]", ms_c1) ELSE (IF sel.pick[2] = 18 THEN RunBlock("states.Here.transitions[4]", ms_c1) ELSE (IF sel.pick[2] = 19 THEN RunBlock("states.Here.transitions[5]", ms_c1) ELSE (IF sel.pick[2] = 20 THEN RunBlock("states.Here.transitions[6]", ms_c1) ELSE (IF sel.pick[2] = 21 THEN RunBlock("states.Here.transitions[7]", ms_c1) ELSE (IF sel.pick[2] = 22 THEN RunBlock("states.Here.transitions[8]", ms_c1) ELSE (IF sel.pick[2] = 23 THEN RunBlock("states.Here.transitions[9]", ms_c1) ELSE (IF sel.pick[2] = 24 THEN RunBlock("states.Here.transitions[10]", ms_c1) ELSE (IF sel.pick[2] = 25 THEN RunBlock("states.Here.transitions[11]", ms_c1) ELSE (IF sel.pick[2] = 26 THEN RunBlock("states.Here.transitions[12]", ms_c1) ELSE (IF sel.pick[2] = 27 THEN RunBlock("states.Here.transitions[13]", ms_c1) ELSE (IF sel.pick[2] = 28 THEN RunBlock("states.Here.transitions[14]", ms_c1) ELSE (IF sel.pick[2] = 29 THEN RunBlock("states.Here.transitions[15]", ms_c1) ELSE (IF sel.pick[2] = 30 THEN RunBlock("states.Here.transitions[16]", ms_c1) ELSE (IF sel.pick[2] = 31 THEN RunBlock("states.Here.transitions[17]", ms_c1) ELSE (IF sel.pick[2] = 32 THEN RunBlock("states.Here.transitions[18]", ms_c1) ELSE (IF sel.pick[2] = 33 THEN RunBlock("states.Here.transitions[19]", ms_c1) ELSE (IF sel.pick[2] = 34 THEN RunBlock("states.Here.transitions[20]", ms_c1) ELSE (IF sel.pick[2] = 35 THEN RunBlock("states.Here.transitions[21]", ms_c1) ELSE (IF sel.pick[2] = 36 THEN RunBlock("states.Here.transitions[22]", ms_c1) ELSE ms_c1))))))))))))))))))))))))))

\* The stage ms_c3 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c3(sel, ms_c2) ==
    IF sel.pick[3] = 1 THEN RunBlock("states.Life.transitions[0]", ms_c2) ELSE (IF sel.pick[3] = 2 THEN RunBlock("states.Life.transitions[1]", ms_c2) ELSE (IF sel.pick[3] = 3 THEN RunBlock("states.Life.transitions[2]", ms_c2) ELSE (IF sel.pick[3] = 4 THEN RunBlock("states.Life.transitions[3]", ms_c2) ELSE (IF sel.pick[3] = 5 THEN RunBlock("states.Life.transitions[4]", ms_c2) ELSE (IF sel.pick[3] = 39 THEN RunBlock("states.Doubt.transitions[1]", ms_c2) ELSE (IF sel.pick[3] = 40 THEN RunBlock("states.Doubt.transitions[2]", ms_c2) ELSE (IF sel.pick[3] = 41 THEN RunBlock("states.Doubt.transitions[3]", ms_c2) ELSE (IF sel.pick[3] = 42 THEN RunBlock("states.Doubt.transitions[4]", ms_c2) ELSE (IF sel.pick[3] = 43 THEN RunBlock("states.Doubt.transitions[5]", ms_c2) ELSE (IF sel.pick[3] = 44 THEN RunBlock("states.Doubt.transitions[6]", ms_c2) ELSE (IF sel.pick[3] = 45 THEN RunBlock("states.Doubt.transitions[7]", ms_c2) ELSE (IF sel.pick[3] = 46 THEN RunBlock("states.Doubt.transitions[8]", ms_c2) ELSE (IF sel.pick[3] = 47 THEN RunBlock("states.Doubt.transitions[9]", ms_c2) ELSE (IF sel.pick[3] = 48 THEN RunBlock("states.Doubt.transitions[10]", ms_c2) ELSE (IF sel.pick[3] = 49 THEN RunBlock("states.Doubt.transitions[11]", ms_c2) ELSE (IF sel.pick[3] = 50 THEN RunBlock("states.Doubt.transitions[12]", ms_c2) ELSE (IF sel.pick[3] = 51 THEN RunBlock("states.Doubt.transitions[13]", ms_c2) ELSE (IF sel.pick[3] = 52 THEN RunBlock("states.Doubt.transitions[14]", ms_c2) ELSE (IF sel.pick[3] = 53 THEN RunBlock("states.Doubt.transitions[15]", ms_c2) ELSE (IF sel.pick[3] = 54 THEN RunBlock("states.Doubt.transitions[16]", ms_c2) ELSE (IF sel.pick[3] = 55 THEN RunBlock("states.Doubt.transitions[17]", ms_c2) ELSE (IF sel.pick[3] = 56 THEN RunBlock("states.Doubt.transitions[18]", ms_c2) ELSE (IF sel.pick[3] = 57 THEN RunBlock("states.Doubt.transitions[19]", ms_c2) ELSE (IF sel.pick[3] = 58 THEN RunBlock("states.Doubt.transitions[20]", ms_c2) ELSE (IF sel.pick[3] = 60 THEN RunBlock("states.Doubt.transitions[22]", ms_c2) ELSE (IF sel.pick[3] = 61 THEN RunBlock("states.Doubt.transitions[23]", ms_c2) ELSE ms_c2))))))))))))))))))))))))))

\* The stage ms_c4 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c4(sel, ms_c3) ==
    IF sel.pick[4] = 62 THEN RunBlock("states.Knowledge.transitions[0]", ms_c3) ELSE (IF sel.pick[4] = 63 THEN RunBlock("states.Knowledge.transitions[1]", ms_c3) ELSE (IF sel.pick[4] = 64 THEN RunBlock("states.Knowledge.transitions[2]", ms_c3) ELSE (IF sel.pick[4] = 65 THEN RunBlock("states.Knowledge.transitions[3]", ms_c3) ELSE (IF sel.pick[4] = 66 THEN RunBlock("states.Knowledge.transitions[4]", ms_c3) ELSE (IF sel.pick[4] = 67 THEN RunBlock("states.Knowledge.transitions[5]", ms_c3) ELSE (IF sel.pick[4] = 68 THEN RunBlock("states.Knowledge.transitions[6]", ms_c3) ELSE (IF sel.pick[4] = 69 THEN RunBlock("states.Knowledge.transitions[7]", ms_c3) ELSE (IF sel.pick[4] = 70 THEN RunBlock("states.Knowledge.transitions[8]", ms_c3) ELSE (IF sel.pick[4] = 71 THEN RunBlock("states.Knowledge.transitions[9]", ms_c3) ELSE (IF sel.pick[4] = 73 THEN RunBlock("states.Knowledge.transitions[11]", ms_c3) ELSE (IF sel.pick[4] = 75 THEN RunBlock("states.Knowledge.transitions[13]", ms_c3) ELSE (IF sel.pick[4] = 76 THEN RunBlock("states.Knowledge.transitions[14]", ms_c3) ELSE (IF sel.pick[4] = 77 THEN RunBlock("states.Knowledge.transitions[15]", ms_c3) ELSE (IF sel.pick[4] = 78 THEN RunBlock("states.Knowledge.transitions[16]", ms_c3) ELSE (IF sel.pick[4] = 79 THEN RunBlock("states.Knowledge.transitions[17]", ms_c3) ELSE (IF sel.pick[4] = 80 THEN RunBlock("states.Knowledge.transitions[18]", ms_c3) ELSE (IF sel.pick[4] = 81 THEN RunBlock("states.Knowledge.transitions[19]", ms_c3) ELSE (IF sel.pick[4] = 82 THEN RunBlock("states.Knowledge.transitions[20]", ms_c3) ELSE (IF sel.pick[4] = 84 THEN RunBlock("states.Knowledge.transitions[22]", ms_c3) ELSE (IF sel.pick[4] = 90 THEN RunBlock("states.Knowledge.transitions[28]", ms_c3) ELSE (IF sel.pick[4] = 92 THEN RunBlock("states.Right.transitions[0]", ms_c3) ELSE (IF sel.pick[4] = 93 THEN RunBlock("states.Right.transitions[1]", ms_c3) ELSE (IF sel.pick[4] = 94 THEN RunBlock("states.Right.transitions[2]", ms_c3) ELSE (IF sel.pick[4] = 95 THEN RunBlock("states.Right.transitions[3]", ms_c3) ELSE (IF sel.pick[4] = 96 THEN RunBlock("states.Right.transitions[4]", ms_c3) ELSE (IF sel.pick[4] = 98 THEN RunBlock("states.Right.transitions[6]", ms_c3) ELSE ms_c3))))))))))))))))))))))))))

\* The stage ms_c5 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c5(sel, ms_c4) ==
    IF sel.pick[5] = 62 THEN RunBlock("states.Knowledge.transitions[0]", ms_c4) ELSE (IF sel.pick[5] = 63 THEN RunBlock("states.Knowledge.transitions[1]", ms_c4) ELSE (IF sel.pick[5] = 64 THEN RunBlock("states.Knowledge.transitions[2]", ms_c4) ELSE (IF sel.pick[5] = 65 THEN RunBlock("states.Knowledge.transitions[3]", ms_c4) ELSE (IF sel.pick[5] = 66 THEN RunBlock("states.Knowledge.transitions[4]", ms_c4) ELSE (IF sel.pick[5] = 67 THEN RunBlock("states.Knowledge.transitions[5]", ms_c4) ELSE (IF sel.pick[5] = 68 THEN RunBlock("states.Knowledge.transitions[6]", ms_c4) ELSE (IF sel.pick[5] = 69 THEN RunBlock("states.Knowledge.transitions[7]", ms_c4) ELSE (IF sel.pick[5] = 70 THEN RunBlock("states.Knowledge.transitions[8]", ms_c4) ELSE (IF sel.pick[5] = 71 THEN RunBlock("states.Knowledge.transitions[9]", ms_c4) ELSE (IF sel.pick[5] = 73 THEN RunBlock("states.Knowledge.transitions[11]", ms_c4) ELSE (IF sel.pick[5] = 75 THEN RunBlock("states.Knowledge.transitions[13]", ms_c4) ELSE (IF sel.pick[5] = 76 THEN RunBlock("states.Knowledge.transitions[14]", ms_c4) ELSE (IF sel.pick[5] = 77 THEN RunBlock("states.Knowledge.transitions[15]", ms_c4) ELSE (IF sel.pick[5] = 78 THEN RunBlock("states.Knowledge.transitions[16]", ms_c4) ELSE (IF sel.pick[5] = 79 THEN RunBlock("states.Knowledge.transitions[17]", ms_c4) ELSE (IF sel.pick[5] = 80 THEN RunBlock("states.Knowledge.transitions[18]", ms_c4) ELSE (IF sel.pick[5] = 81 THEN RunBlock("states.Knowledge.transitions[19]", ms_c4) ELSE (IF sel.pick[5] = 82 THEN RunBlock("states.Knowledge.transitions[20]", ms_c4) ELSE (IF sel.pick[5] = 84 THEN RunBlock("states.Knowledge.transitions[22]", ms_c4) ELSE (IF sel.pick[5] = 90 THEN RunBlock("states.Knowledge.transitions[28]", ms_c4) ELSE (IF sel.pick[5] = 101 THEN RunBlock("states.Awaited.transitions[1]", ms_c4) ELSE ms_c4)))))))))))))))))))))

\* The stage ms_c6 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c6(sel, ms_c5) ==
    IF sel.pick[6] = 62 THEN RunBlock("states.Knowledge.transitions[0]", ms_c5) ELSE (IF sel.pick[6] = 63 THEN RunBlock("states.Knowledge.transitions[1]", ms_c5) ELSE (IF sel.pick[6] = 64 THEN RunBlock("states.Knowledge.transitions[2]", ms_c5) ELSE (IF sel.pick[6] = 65 THEN RunBlock("states.Knowledge.transitions[3]", ms_c5) ELSE (IF sel.pick[6] = 66 THEN RunBlock("states.Knowledge.transitions[4]", ms_c5) ELSE (IF sel.pick[6] = 67 THEN RunBlock("states.Knowledge.transitions[5]", ms_c5) ELSE (IF sel.pick[6] = 68 THEN RunBlock("states.Knowledge.transitions[6]", ms_c5) ELSE (IF sel.pick[6] = 69 THEN RunBlock("states.Knowledge.transitions[7]", ms_c5) ELSE (IF sel.pick[6] = 70 THEN RunBlock("states.Knowledge.transitions[8]", ms_c5) ELSE (IF sel.pick[6] = 71 THEN RunBlock("states.Knowledge.transitions[9]", ms_c5) ELSE (IF sel.pick[6] = 73 THEN RunBlock("states.Knowledge.transitions[11]", ms_c5) ELSE (IF sel.pick[6] = 75 THEN RunBlock("states.Knowledge.transitions[13]", ms_c5) ELSE (IF sel.pick[6] = 76 THEN RunBlock("states.Knowledge.transitions[14]", ms_c5) ELSE (IF sel.pick[6] = 77 THEN RunBlock("states.Knowledge.transitions[15]", ms_c5) ELSE (IF sel.pick[6] = 78 THEN RunBlock("states.Knowledge.transitions[16]", ms_c5) ELSE (IF sel.pick[6] = 79 THEN RunBlock("states.Knowledge.transitions[17]", ms_c5) ELSE (IF sel.pick[6] = 80 THEN RunBlock("states.Knowledge.transitions[18]", ms_c5) ELSE (IF sel.pick[6] = 81 THEN RunBlock("states.Knowledge.transitions[19]", ms_c5) ELSE (IF sel.pick[6] = 82 THEN RunBlock("states.Knowledge.transitions[20]", ms_c5) ELSE (IF sel.pick[6] = 84 THEN RunBlock("states.Knowledge.transitions[22]", ms_c5) ELSE (IF sel.pick[6] = 90 THEN RunBlock("states.Knowledge.transitions[28]", ms_c5) ELSE (IF sel.pick[6] = 103 THEN RunBlock("states.ToAsk.transitions[0]", ms_c5) ELSE (IF sel.pick[6] = 104 THEN RunBlock("states.ToAsk.transitions[1]", ms_c5) ELSE ms_c5))))))))))))))))))))))

\* The stage ms_c7 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c7(sel, ms_c6) ==
    IF sel.pick[7] = 62 THEN RunBlock("states.Knowledge.transitions[0]", ms_c6) ELSE (IF sel.pick[7] = 63 THEN RunBlock("states.Knowledge.transitions[1]", ms_c6) ELSE (IF sel.pick[7] = 64 THEN RunBlock("states.Knowledge.transitions[2]", ms_c6) ELSE (IF sel.pick[7] = 65 THEN RunBlock("states.Knowledge.transitions[3]", ms_c6) ELSE (IF sel.pick[7] = 66 THEN RunBlock("states.Knowledge.transitions[4]", ms_c6) ELSE (IF sel.pick[7] = 67 THEN RunBlock("states.Knowledge.transitions[5]", ms_c6) ELSE (IF sel.pick[7] = 68 THEN RunBlock("states.Knowledge.transitions[6]", ms_c6) ELSE (IF sel.pick[7] = 69 THEN RunBlock("states.Knowledge.transitions[7]", ms_c6) ELSE (IF sel.pick[7] = 70 THEN RunBlock("states.Knowledge.transitions[8]", ms_c6) ELSE (IF sel.pick[7] = 71 THEN RunBlock("states.Knowledge.transitions[9]", ms_c6) ELSE (IF sel.pick[7] = 73 THEN RunBlock("states.Knowledge.transitions[11]", ms_c6) ELSE (IF sel.pick[7] = 75 THEN RunBlock("states.Knowledge.transitions[13]", ms_c6) ELSE (IF sel.pick[7] = 76 THEN RunBlock("states.Knowledge.transitions[14]", ms_c6) ELSE (IF sel.pick[7] = 77 THEN RunBlock("states.Knowledge.transitions[15]", ms_c6) ELSE (IF sel.pick[7] = 78 THEN RunBlock("states.Knowledge.transitions[16]", ms_c6) ELSE (IF sel.pick[7] = 79 THEN RunBlock("states.Knowledge.transitions[17]", ms_c6) ELSE (IF sel.pick[7] = 80 THEN RunBlock("states.Knowledge.transitions[18]", ms_c6) ELSE (IF sel.pick[7] = 81 THEN RunBlock("states.Knowledge.transitions[19]", ms_c6) ELSE (IF sel.pick[7] = 82 THEN RunBlock("states.Knowledge.transitions[20]", ms_c6) ELSE (IF sel.pick[7] = 84 THEN RunBlock("states.Knowledge.transitions[22]", ms_c6) ELSE (IF sel.pick[7] = 90 THEN RunBlock("states.Knowledge.transitions[28]", ms_c6) ELSE (IF sel.pick[7] = 107 THEN RunBlock("states.Waiting.transitions[2]", ms_c6) ELSE (IF sel.pick[7] = 108 THEN RunBlock("states.Waiting.transitions[3]", ms_c6) ELSE (IF sel.pick[7] = 109 THEN RunBlock("states.Waiting.transitions[4]", ms_c6) ELSE (IF sel.pick[7] = 110 THEN RunBlock("states.Waiting.transitions[5]", ms_c6) ELSE (IF sel.pick[7] = 111 THEN RunBlock("states.Waiting.transitions[6]", ms_c6) ELSE (IF sel.pick[7] = 112 THEN RunBlock("states.Waiting.transitions[7]", ms_c6) ELSE (IF sel.pick[7] = 113 THEN RunBlock("states.Waiting.transitions[8]", ms_c6) ELSE ms_c6)))))))))))))))))))))))))))

\* The stage ms_c8 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_c8(sel, ms_c7) ==
    IF sel.pick[8] = 62 THEN RunBlock("states.Knowledge.transitions[0]", ms_c7) ELSE (IF sel.pick[8] = 63 THEN RunBlock("states.Knowledge.transitions[1]", ms_c7) ELSE (IF sel.pick[8] = 64 THEN RunBlock("states.Knowledge.transitions[2]", ms_c7) ELSE (IF sel.pick[8] = 65 THEN RunBlock("states.Knowledge.transitions[3]", ms_c7) ELSE (IF sel.pick[8] = 66 THEN RunBlock("states.Knowledge.transitions[4]", ms_c7) ELSE (IF sel.pick[8] = 67 THEN RunBlock("states.Knowledge.transitions[5]", ms_c7) ELSE (IF sel.pick[8] = 68 THEN RunBlock("states.Knowledge.transitions[6]", ms_c7) ELSE (IF sel.pick[8] = 69 THEN RunBlock("states.Knowledge.transitions[7]", ms_c7) ELSE (IF sel.pick[8] = 70 THEN RunBlock("states.Knowledge.transitions[8]", ms_c7) ELSE (IF sel.pick[8] = 71 THEN RunBlock("states.Knowledge.transitions[9]", ms_c7) ELSE (IF sel.pick[8] = 73 THEN RunBlock("states.Knowledge.transitions[11]", ms_c7) ELSE (IF sel.pick[8] = 75 THEN RunBlock("states.Knowledge.transitions[13]", ms_c7) ELSE (IF sel.pick[8] = 76 THEN RunBlock("states.Knowledge.transitions[14]", ms_c7) ELSE (IF sel.pick[8] = 77 THEN RunBlock("states.Knowledge.transitions[15]", ms_c7) ELSE (IF sel.pick[8] = 78 THEN RunBlock("states.Knowledge.transitions[16]", ms_c7) ELSE (IF sel.pick[8] = 79 THEN RunBlock("states.Knowledge.transitions[17]", ms_c7) ELSE (IF sel.pick[8] = 80 THEN RunBlock("states.Knowledge.transitions[18]", ms_c7) ELSE (IF sel.pick[8] = 81 THEN RunBlock("states.Knowledge.transitions[19]", ms_c7) ELSE (IF sel.pick[8] = 82 THEN RunBlock("states.Knowledge.transitions[20]", ms_c7) ELSE (IF sel.pick[8] = 84 THEN RunBlock("states.Knowledge.transitions[22]", ms_c7) ELSE (IF sel.pick[8] = 90 THEN RunBlock("states.Knowledge.transitions[28]", ms_c7) ELSE (IF sel.pick[8] = 114 THEN RunBlock("states.NoWay.transitions[0]", ms_c7) ELSE (IF sel.pick[8] = 115 THEN RunBlock("states.NoWay.transitions[1]", ms_c7) ELSE (IF sel.pick[8] = 116 THEN RunBlock("states.NoWay.transitions[2]", ms_c7) ELSE (IF sel.pick[8] = 117 THEN RunBlock("states.NoWay.transitions[3]", ms_c7) ELSE (IF sel.pick[8] = 118 THEN RunBlock("states.NoWay.transitions[4]", ms_c7) ELSE (IF sel.pick[8] = 120 THEN RunBlock("states.NoWay.transitions[6]", ms_c7) ELSE ms_c7))))))))))))))))))))))))))

\* The stage ms_nd1 of Microstep.
\* @type: ($fmachine, Bool) => $fmachine;
Microstep_nd1(ms_fired, ms_fp0) ==
    LET ms_nd1a == [ms_fired EXCEPT !.conf.s_Member = TRUE]
    IN  IF ms_fp0 THEN ms_nd1a ELSE ms_fired

\* The stage ms_nd2 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd2(ms_in1, ms_nd1) ==
    LET ms_nd2a == [ms_nd1 EXCEPT !.conf.s_Life = TRUE]
    IN  IF ms_in1 THEN ms_nd2a ELSE ms_nd1

\* The stage ms_nd3 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd3(ms_in2, ms_nd2) ==
    LET ms_nd3a == [ms_nd2 EXCEPT !.conf.s_None = TRUE]
    IN  IF ms_in2 THEN ms_nd3a ELSE ms_nd2

\* The stage ms_nd4 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd4(ms_fr3, ms_nd3) ==
    LET ms_nd4a == [ms_nd3 EXCEPT !.conf.s_Here = TRUE]
        ms_nd4b == RunBlock("onentry Here", ms_nd4a)
    IN  IF ms_fr3 THEN ms_nd4b ELSE ms_nd3

\* The stage ms_nd5 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd5(sel, ms_nd4) ==
    LET ms_nd5a == [ms_nd4 EXCEPT !.conf.s_Doubt = TRUE]
    IN  IF (sel.pick[2] = 37) THEN ms_nd5a ELSE ms_nd4

\* The stage ms_nd6 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd6(ms_in5, ms_nd5) ==
    LET ms_nd6a == [ms_nd5 EXCEPT !.conf.s_Knowledge = TRUE]
    IN  IF ms_in5 THEN ms_nd6a ELSE ms_nd5

\* The stage ms_nd7 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd7(ms_in6, ms_nd6) ==
    LET ms_nd7a == [ms_nd6 EXCEPT !.conf.s_Right = TRUE]
        ms_nd7b == RunBlock("onentry Right", ms_nd7a)
    IN  IF ms_in6 THEN ms_nd7b ELSE ms_nd6

\* The stage ms_nd8 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd8(ms_fr7, ms_nd7) ==
    LET ms_nd8a == [ms_nd7 EXCEPT !.conf.s_Awaited = TRUE]
        ms_nd8b == RunBlock("onentry Awaited", ms_nd8a)
    IN  IF ms_fr7 THEN ms_nd8b ELSE ms_nd7

\* The stage ms_nd9 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nd9(ms_fr8, ms_nd8) ==
    LET ms_nd9a == [ms_nd8 EXCEPT !.conf.s_ToAsk = TRUE]
        ms_nd9b == RunBlock("onentry ToAsk", ms_nd9a)
    IN  IF ms_fr8 THEN ms_nd9b ELSE ms_nd8

\* The stage ms_nd10 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd10(sel, ms_nd9) ==
    LET ms_nd10a == [ms_nd9 EXCEPT !.conf.s_Waiting = TRUE]
        ms_nd10b == RunBlock("onentry Waiting", ms_nd10a)
    IN  IF (sel.pick[6] = 103) THEN ms_nd10b ELSE ms_nd9

\* The stage ms_nd11 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nd11(sel, ms_nd10) ==
    LET ms_nd11a == [ms_nd10 EXCEPT !.conf.s_NoWay = TRUE]
        ms_nd11b == RunBlock("onentry NoWay", ms_nd11a)
    IN  IF (sel.pick[7] = 113) THEN ms_nd11b ELSE ms_nd10

\* The stage ms_nr1 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr1(sel, ms_fired) ==
    LET ms_nr1a == [ms_fired EXCEPT !.conf.s_NoWay = TRUE]
        ms_nr1b == RunBlock("onentry NoWay", ms_nr1a)
    IN  IF (sel.pick[7] = 113) THEN ms_nr1b ELSE ms_fired

\* The stage ms_nr2 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr2(sel, ms_nr1) ==
    LET ms_nr2a == [ms_nr1 EXCEPT !.conf.s_Waiting = TRUE]
        ms_nr2b == RunBlock("onentry Waiting", ms_nr2a)
    IN  IF (sel.pick[6] = 103) THEN ms_nr2b ELSE ms_nr1

\* The stage ms_nr3 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr3(ms_fr8, ms_nr2) ==
    LET ms_nr3a == [ms_nr2 EXCEPT !.conf.s_ToAsk = TRUE]
        ms_nr3b == RunBlock("onentry ToAsk", ms_nr3a)
    IN  IF ms_fr8 THEN ms_nr3b ELSE ms_nr2

\* The stage ms_nr4 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr4(ms_fr7, ms_nr3) ==
    LET ms_nr4a == [ms_nr3 EXCEPT !.conf.s_Awaited = TRUE]
        ms_nr4b == RunBlock("onentry Awaited", ms_nr4a)
    IN  IF ms_fr7 THEN ms_nr4b ELSE ms_nr3

\* The stage ms_nr5 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr5(ms_in6, ms_nr4) ==
    LET ms_nr5a == [ms_nr4 EXCEPT !.conf.s_Right = TRUE]
        ms_nr5b == RunBlock("onentry Right", ms_nr5a)
    IN  IF ms_in6 THEN ms_nr5b ELSE ms_nr4

\* The stage ms_nr6 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr6(ms_in5, ms_nr5) ==
    LET ms_nr6a == [ms_nr5 EXCEPT !.conf.s_Knowledge = TRUE]
    IN  IF ms_in5 THEN ms_nr6a ELSE ms_nr5

\* The stage ms_nr7 of Microstep.
\* @type: ($fselection, $fmachine) => $fmachine;
Microstep_nr7(sel, ms_nr6) ==
    LET ms_nr7a == [ms_nr6 EXCEPT !.conf.s_Doubt = TRUE]
    IN  IF (sel.pick[2] = 37) THEN ms_nr7a ELSE ms_nr6

\* The stage ms_nr8 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr8(ms_fr3, ms_nr7) ==
    LET ms_nr8a == [ms_nr7 EXCEPT !.conf.s_Here = TRUE]
        ms_nr8b == RunBlock("onentry Here", ms_nr8a)
    IN  IF ms_fr3 THEN ms_nr8b ELSE ms_nr7

\* The stage ms_nr9 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr9(ms_in2, ms_nr8) ==
    LET ms_nr9a == [ms_nr8 EXCEPT !.conf.s_None = TRUE]
    IN  IF ms_in2 THEN ms_nr9a ELSE ms_nr8

\* The stage ms_nr10 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr10(ms_in1, ms_nr9) ==
    LET ms_nr10a == [ms_nr9 EXCEPT !.conf.s_Life = TRUE]
    IN  IF ms_in1 THEN ms_nr10a ELSE ms_nr9

\* The stage ms_nr11 of Microstep.
\* @type: (Bool, $fmachine) => $fmachine;
Microstep_nr11(ms_fp0, ms_nr10) ==
    LET ms_nr11a == [ms_nr10 EXCEPT !.conf.s_Member = TRUE]
    IN  IF ms_fp0 THEN ms_nr11a ELSE ms_nr10

\* AppendixD.tla's Microstep.
\* @type: ($fselection, $fmachine) => $fresult;
Microstep(sel, m) ==
    LET ms_d1_1 == ((sel.pick[1] = 6) \/ (sel.pick[1] = 7) \/ (sel.pick[1] = 8) \/ (sel.pick[1] = 9) \/ (sel.pick[1] = 10) \/ (sel.pick[1] = 11) \/ (sel.pick[1] = 12) \/ (sel.pick[1] = 13))
        ms_d2_1 == ((sel.pick[2] = 36) \/ (sel.pick[2] = 37))
        ms_d3_1 == ((sel.pick[3] = 39) \/ (sel.pick[3] = 40) \/ (sel.pick[3] = 41) \/ (sel.pick[3] = 42) \/ (sel.pick[3] = 43) \/ (sel.pick[3] = 44) \/ (sel.pick[3] = 45) \/ (sel.pick[3] = 46) \/ (sel.pick[3] = 47) \/ (sel.pick[3] = 48) \/ (sel.pick[3] = 49) \/ (sel.pick[3] = 50) \/ (sel.pick[3] = 51) \/ (sel.pick[3] = 54) \/ (sel.pick[3] = 55) \/ (sel.pick[3] = 56) \/ (sel.pick[3] = 57) \/ (sel.pick[3] = 58) \/ (sel.pick[3] = 60) \/ (sel.pick[3] = 61))
        ms_d4_5 == ((sel.pick[4] = 62) \/ (sel.pick[4] = 64) \/ (sel.pick[4] = 66) \/ (sel.pick[4] = 67) \/ (sel.pick[4] = 68) \/ (sel.pick[4] = 69) \/ (sel.pick[4] = 71) \/ (sel.pick[4] = 75) \/ (sel.pick[4] = 81) \/ (sel.pick[4] = 89) \/ (sel.pick[4] = 93) \/ (sel.pick[4] = 94) \/ (sel.pick[4] = 97) \/ (sel.pick[4] = 98))
        ms_d5_5 == ((sel.pick[5] = 62) \/ (sel.pick[5] = 64) \/ (sel.pick[5] = 66) \/ (sel.pick[5] = 67) \/ (sel.pick[5] = 68) \/ (sel.pick[5] = 69) \/ (sel.pick[5] = 71) \/ (sel.pick[5] = 75) \/ (sel.pick[5] = 81) \/ (sel.pick[5] = 89) \/ (sel.pick[5] = 100) \/ (sel.pick[5] = 101) \/ (sel.pick[5] = 102))
        ms_d6_5 == ((sel.pick[6] = 62) \/ (sel.pick[6] = 64) \/ (sel.pick[6] = 66) \/ (sel.pick[6] = 67) \/ (sel.pick[6] = 68) \/ (sel.pick[6] = 69) \/ (sel.pick[6] = 71) \/ (sel.pick[6] = 75) \/ (sel.pick[6] = 81) \/ (sel.pick[6] = 89) \/ (sel.pick[6] = 103) \/ (sel.pick[6] = 104))
        ms_d7_5 == ((sel.pick[7] = 62) \/ (sel.pick[7] = 64) \/ (sel.pick[7] = 66) \/ (sel.pick[7] = 67) \/ (sel.pick[7] = 68) \/ (sel.pick[7] = 69) \/ (sel.pick[7] = 71) \/ (sel.pick[7] = 75) \/ (sel.pick[7] = 81) \/ (sel.pick[7] = 89) \/ (sel.pick[7] = 105) \/ (sel.pick[7] = 106) \/ (sel.pick[7] = 107) \/ (sel.pick[7] = 108) \/ (sel.pick[7] = 110) \/ (sel.pick[7] = 112) \/ (sel.pick[7] = 113))
        ms_d8_5 == ((sel.pick[8] = 62) \/ (sel.pick[8] = 64) \/ (sel.pick[8] = 66) \/ (sel.pick[8] = 67) \/ (sel.pick[8] = 68) \/ (sel.pick[8] = 69) \/ (sel.pick[8] = 71) \/ (sel.pick[8] = 75) \/ (sel.pick[8] = 81) \/ (sel.pick[8] = 89) \/ (sel.pick[8] = 114) \/ (sel.pick[8] = 115) \/ (sel.pick[8] = 117) \/ (sel.pick[8] = 119) \/ (sel.pick[8] = 120))
        ms_ex2 == (m.conf.s_None /\ (ms_d1_1 \/ ms_d2_1 \/ ms_d3_1))
        ms_ex3 == (m.conf.s_Here /\ (ms_d1_1 \/ ms_d2_1 \/ ms_d3_1))
        ms_ex4 == (m.conf.s_Doubt /\ (ms_d1_1 \/ ms_d2_1 \/ ms_d3_1))
        ms_ex6 == (m.conf.s_Right /\ (ms_d4_5 \/ ms_d5_5 \/ ms_d6_5 \/ ms_d7_5 \/ ms_d8_5))
        ms_ex7 == (m.conf.s_Awaited /\ (ms_d4_5 \/ ms_d5_5 \/ ms_d6_5 \/ ms_d7_5 \/ ms_d8_5))
        ms_ex8 == (m.conf.s_ToAsk /\ (ms_d4_5 \/ ms_d5_5 \/ ms_d6_5 \/ ms_d7_5 \/ ms_d8_5))
        ms_ex9 == (m.conf.s_Waiting /\ (ms_d4_5 \/ ms_d5_5 \/ ms_d6_5 \/ ms_d7_5 \/ ms_d8_5))
        ms_ex10 == (m.conf.s_NoWay /\ (ms_d4_5 \/ ms_d5_5 \/ ms_d6_5 \/ ms_d7_5 \/ ms_d8_5))
        ms_xr1 == Microstep_xr1(m, ms_ex10)
        ms_xr2 == Microstep_xr2(ms_ex9, ms_xr1)
        ms_xr3 == Microstep_xr3(ms_ex8, ms_xr2)
        ms_xr4 == Microstep_xr4(ms_ex7, ms_xr3)
        ms_xr5 == Microstep_xr5(ms_ex6, ms_xr4)
        ms_xr6 == Microstep_xr6(ms_ex4, ms_xr5)
        ms_xr7 == Microstep_xr7(ms_ex3, ms_xr6)
        ms_xr8 == Microstep_xr8(ms_ex2, ms_xr7)
        ms_xo1 == Microstep_xo1(m, ms_ex2)
        ms_xo2 == Microstep_xo2(ms_ex3, ms_xo1)
        ms_xo3 == Microstep_xo3(ms_ex4, ms_xo2)
        ms_xo4 == Microstep_xo4(ms_ex6, ms_xo3)
        ms_xo5 == Microstep_xo5(ms_ex7, ms_xo4)
        ms_xo6 == Microstep_xo6(ms_ex8, ms_xo5)
        ms_xo7 == Microstep_xo7(ms_ex9, ms_xo6)
        ms_xo8 == Microstep_xo8(ms_ex10, ms_xo7)
        ms_exited == IF ExitOrder THEN ms_xr8 ELSE ms_xo8
        ms_left == Microstep_left(ms_ex2, ms_ex3, ms_ex4, ms_ex6, ms_ex7, ms_ex8, ms_ex9, ms_ex10, ms_exited)
        \* @type: Seq(Str);
        ms_exitSeq == IF ExitOrder THEN (IF ms_ex10 THEN <<"NoWay">> ELSE <<>>) \o (IF ms_ex9 THEN <<"Waiting">> ELSE <<>>) \o (IF ms_ex8 THEN <<"ToAsk">> ELSE <<>>) \o (IF ms_ex7 THEN <<"Awaited">> ELSE <<>>) \o (IF ms_ex6 THEN <<"Right">> ELSE <<>>) \o (IF ms_ex4 THEN <<"Doubt">> ELSE <<>>) \o (IF ms_ex3 THEN <<"Here">> ELSE <<>>) \o (IF ms_ex2 THEN <<"None">> ELSE <<>>) ELSE (IF ms_ex2 THEN <<"None">> ELSE <<>>) \o (IF ms_ex3 THEN <<"Here">> ELSE <<>>) \o (IF ms_ex4 THEN <<"Doubt">> ELSE <<>>) \o (IF ms_ex6 THEN <<"Right">> ELSE <<>>) \o (IF ms_ex7 THEN <<"Awaited">> ELSE <<>>) \o (IF ms_ex8 THEN <<"ToAsk">> ELSE <<>>) \o (IF ms_ex9 THEN <<"Waiting">> ELSE <<>>) \o (IF ms_ex10 THEN <<"NoWay">> ELSE <<>>)
        ms_c1 == Microstep_c1(sel, ms_left)
        ms_c2 == Microstep_c2(sel, ms_c1)
        ms_c3 == Microstep_c3(sel, ms_c2)
        ms_c4 == Microstep_c4(sel, ms_c3)
        ms_c5 == Microstep_c5(sel, ms_c4)
        ms_c6 == Microstep_c6(sel, ms_c5)
        ms_c7 == Microstep_c7(sel, ms_c6)
        ms_c8 == Microstep_c8(sel, ms_c7)
        ms_fired == ms_c8
        ms_fp0 == (((sel.pick[1] = 6) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[1] = 7) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[1] = 8) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[1] = 9) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[1] = 10) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[1] = 11) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[1] = 12) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[1] = 13) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[2] = 36) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[2] = 37) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 39) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 40) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 41) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 42) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 43) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 44) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 45) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 46) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 47) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 48) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 49) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 50) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 51) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 54) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 55) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 56) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 57) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 58) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 60) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[3] = 61) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 93) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 94) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 97) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[4] = 98) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 100) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 101) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[5] = 102) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 103) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[6] = 104) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 105) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 106) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 107) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 108) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 110) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 112) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[7] = 113) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 114) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 115) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 117) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 119) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member) \/ ((sel.pick[8] = 120) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Member))
        ms_fp1 == (((sel.pick[1] = 6) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[1] = 7) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[1] = 8) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[1] = 9) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[1] = 10) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[1] = 11) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[1] = 12) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[1] = 13) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[2] = 36) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[2] = 37) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 39) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 40) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 41) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 42) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 43) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 44) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 45) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 46) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 47) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 48) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 49) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 50) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 51) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 54) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 55) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 56) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 57) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 58) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 60) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life) \/ ((sel.pick[3] = 61) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Life))
        ms_fr2 == ((sel.pick[2] = 36) \/ (sel.pick[3] = 60) \/ (sel.pick[3] = 61))
        ms_fr3 == ((sel.pick[1] = 6) \/ (sel.pick[1] = 7) \/ (sel.pick[1] = 8) \/ (sel.pick[1] = 9) \/ (sel.pick[1] = 10) \/ (sel.pick[1] = 11) \/ (sel.pick[1] = 12) \/ (sel.pick[1] = 13) \/ (sel.pick[3] = 39) \/ (sel.pick[3] = 40) \/ (sel.pick[3] = 41) \/ (sel.pick[3] = 42) \/ (sel.pick[3] = 43) \/ (sel.pick[3] = 44) \/ (sel.pick[3] = 45) \/ (sel.pick[3] = 46) \/ (sel.pick[3] = 47) \/ (sel.pick[3] = 48) \/ (sel.pick[3] = 49) \/ (sel.pick[3] = 50) \/ (sel.pick[3] = 51) \/ (sel.pick[3] = 54) \/ (sel.pick[3] = 55) \/ (sel.pick[3] = 56) \/ (sel.pick[3] = 57) \/ (sel.pick[3] = 58))
        ms_fp5 == (((sel.pick[4] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 93) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 94) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 97) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[4] = 98) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 100) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 101) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[5] = 102) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 103) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[6] = 104) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 105) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 106) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 107) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 108) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 110) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 112) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[7] = 113) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 62) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 64) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 66) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 67) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 68) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 69) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 71) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 75) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 81) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 89) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 114) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 115) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 117) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 119) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge) \/ ((sel.pick[8] = 120) /\ EnterAncestors /\ EntryUpToActive /\ ~ms_fired.conf.s_Knowledge))
        ms_fr6 == ((sel.pick[4] = 66) \/ (sel.pick[4] = 67) \/ (sel.pick[4] = 69) \/ (sel.pick[4] = 75) \/ (sel.pick[5] = 66) \/ (sel.pick[5] = 67) \/ (sel.pick[5] = 69) \/ (sel.pick[5] = 75) \/ (sel.pick[5] = 101) \/ (sel.pick[6] = 66) \/ (sel.pick[6] = 67) \/ (sel.pick[6] = 69) \/ (sel.pick[6] = 75) \/ (sel.pick[7] = 66) \/ (sel.pick[7] = 67) \/ (sel.pick[7] = 69) \/ (sel.pick[7] = 75) \/ (sel.pick[7] = 108) \/ (sel.pick[7] = 110) \/ (sel.pick[8] = 66) \/ (sel.pick[8] = 67) \/ (sel.pick[8] = 69) \/ (sel.pick[8] = 75) \/ (sel.pick[8] = 115) \/ (sel.pick[8] = 117))
        ms_fr7 == ((sel.pick[4] = 98) \/ (sel.pick[7] = 107) \/ (sel.pick[8] = 114) \/ (sel.pick[8] = 120))
        ms_fr8 == ((sel.pick[4] = 62) \/ (sel.pick[4] = 64) \/ (sel.pick[4] = 68) \/ (sel.pick[4] = 71) \/ (sel.pick[4] = 81) \/ (sel.pick[4] = 89) \/ (sel.pick[4] = 93) \/ (sel.pick[4] = 94) \/ (sel.pick[4] = 97) \/ (sel.pick[5] = 62) \/ (sel.pick[5] = 64) \/ (sel.pick[5] = 68) \/ (sel.pick[5] = 71) \/ (sel.pick[5] = 81) \/ (sel.pick[5] = 89) \/ (sel.pick[5] = 100) \/ (sel.pick[5] = 102) \/ (sel.pick[6] = 62) \/ (sel.pick[6] = 64) \/ (sel.pick[6] = 68) \/ (sel.pick[6] = 71) \/ (sel.pick[6] = 81) \/ (sel.pick[6] = 89) \/ (sel.pick[6] = 104) \/ (sel.pick[7] = 62) \/ (sel.pick[7] = 64) \/ (sel.pick[7] = 68) \/ (sel.pick[7] = 71) \/ (sel.pick[7] = 81) \/ (sel.pick[7] = 89) \/ (sel.pick[7] = 105) \/ (sel.pick[7] = 106) \/ (sel.pick[7] = 112) \/ (sel.pick[8] = 62) \/ (sel.pick[8] = 64) \/ (sel.pick[8] = 68) \/ (sel.pick[8] = 71) \/ (sel.pick[8] = 81) \/ (sel.pick[8] = 89) \/ (sel.pick[8] = 119))
        ms_in1 == ((FillParallel /\ ms_fp0 /\ ~(ms_fp1 \/ ms_fr2 \/ ms_fr3 \/ (sel.pick[2] = 37))) \/ ms_fp1)
        ms_df1 == (FillParallel /\ ms_fp0 /\ ~(ms_fp1 \/ ms_fr2 \/ ms_fr3 \/ (sel.pick[2] = 37)))
        ms_in2 == (ms_fr2 \/ ms_df1)
        ms_in5 == ((FillParallel /\ ms_fp0 /\ ~(ms_fp5 \/ ms_fr6 \/ ms_fr7 \/ ms_fr8 \/ (sel.pick[6] = 103) \/ (sel.pick[7] = 113))) \/ ms_fp5)
        ms_df5 == (FillParallel /\ ms_fp0 /\ ~(ms_fp5 \/ ms_fr6 \/ ms_fr7 \/ ms_fr8 \/ (sel.pick[6] = 103) \/ (sel.pick[7] = 113)))
        ms_in6 == (ms_fr6 \/ ms_df5)
        ms_nd1 == Microstep_nd1(ms_fired, ms_fp0)
        ms_nd2 == Microstep_nd2(ms_in1, ms_nd1)
        ms_nd3 == Microstep_nd3(ms_in2, ms_nd2)
        ms_nd4 == Microstep_nd4(ms_fr3, ms_nd3)
        ms_nd5 == Microstep_nd5(sel, ms_nd4)
        ms_nd6 == Microstep_nd6(ms_in5, ms_nd5)
        ms_nd7 == Microstep_nd7(ms_in6, ms_nd6)
        ms_nd8 == Microstep_nd8(ms_fr7, ms_nd7)
        ms_nd9 == Microstep_nd9(ms_fr8, ms_nd8)
        ms_nd10 == Microstep_nd10(sel, ms_nd9)
        ms_nd11 == Microstep_nd11(sel, ms_nd10)
        ms_nr1 == Microstep_nr1(sel, ms_fired)
        ms_nr2 == Microstep_nr2(sel, ms_nr1)
        ms_nr3 == Microstep_nr3(ms_fr8, ms_nr2)
        ms_nr4 == Microstep_nr4(ms_fr7, ms_nr3)
        ms_nr5 == Microstep_nr5(ms_in6, ms_nr4)
        ms_nr6 == Microstep_nr6(ms_in5, ms_nr5)
        ms_nr7 == Microstep_nr7(sel, ms_nr6)
        ms_nr8 == Microstep_nr8(ms_fr3, ms_nr7)
        ms_nr9 == Microstep_nr9(ms_in2, ms_nr8)
        ms_nr10 == Microstep_nr10(ms_in1, ms_nr9)
        ms_nr11 == Microstep_nr11(ms_fp0, ms_nr10)
        ms_entered == IF EntryOrder THEN ms_nd11 ELSE ms_nr11
        \* @type: Seq(Str);
        ms_entrySeq == IF EntryOrder THEN (IF ms_fp0 THEN <<"Member">> ELSE <<>>) \o (IF ms_in1 THEN <<"Life">> ELSE <<>>) \o (IF ms_in2 THEN <<"None">> ELSE <<>>) \o (IF ms_fr3 THEN <<"Here">> ELSE <<>>) \o (IF (sel.pick[2] = 37) THEN <<"Doubt">> ELSE <<>>) \o (IF ms_in5 THEN <<"Knowledge">> ELSE <<>>) \o (IF ms_in6 THEN <<"Right">> ELSE <<>>) \o (IF ms_fr7 THEN <<"Awaited">> ELSE <<>>) \o (IF ms_fr8 THEN <<"ToAsk">> ELSE <<>>) \o (IF (sel.pick[6] = 103) THEN <<"Waiting">> ELSE <<>>) \o (IF (sel.pick[7] = 113) THEN <<"NoWay">> ELSE <<>>) ELSE (IF (sel.pick[7] = 113) THEN <<"NoWay">> ELSE <<>>) \o (IF (sel.pick[6] = 103) THEN <<"Waiting">> ELSE <<>>) \o (IF ms_fr8 THEN <<"ToAsk">> ELSE <<>>) \o (IF ms_fr7 THEN <<"Awaited">> ELSE <<>>) \o (IF ms_in6 THEN <<"Right">> ELSE <<>>) \o (IF ms_in5 THEN <<"Knowledge">> ELSE <<>>) \o (IF (sel.pick[2] = 37) THEN <<"Doubt">> ELSE <<>>) \o (IF ms_fr3 THEN <<"Here">> ELSE <<>>) \o (IF ms_in2 THEN <<"None">> ELSE <<>>) \o (IF ms_in1 THEN <<"Life">> ELSE <<>>) \o (IF ms_fp0 THEN <<"Member">> ELSE <<>>)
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
    LET st_nd1a == [st_bound EXCEPT !.conf.s_Member = TRUE]
    IN  st_nd1a

\* The stage st_nd2 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nd2(st_nd1) ==
    LET st_nd2a == [st_nd1 EXCEPT !.conf.s_Life = TRUE]
    IN  IF FillParallel THEN st_nd2a ELSE st_nd1

\* The stage st_nd3 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nd3(st_nd2) ==
    LET st_nd3a == [st_nd2 EXCEPT !.conf.s_None = TRUE]
    IN  IF FillParallel THEN st_nd3a ELSE st_nd2

\* The stage st_nd6 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nd6(st_nd3) ==
    LET st_nd6a == [st_nd3 EXCEPT !.conf.s_Knowledge = TRUE]
    IN  IF FillParallel THEN st_nd6a ELSE st_nd3

\* The stage st_nd7 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nd7(st_nd6) ==
    LET st_nd7a == [st_nd6 EXCEPT !.conf.s_Right = TRUE]
        st_nd7b == RunBlock("onentry Right", st_nd7a)
    IN  IF FillParallel THEN st_nd7b ELSE st_nd6

\* The stage st_nr5 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nr5(st_bound) ==
    LET st_nr5a == [st_bound EXCEPT !.conf.s_Right = TRUE]
        st_nr5b == RunBlock("onentry Right", st_nr5a)
    IN  IF FillParallel THEN st_nr5b ELSE st_bound

\* The stage st_nr6 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nr6(st_nr5) ==
    LET st_nr6a == [st_nr5 EXCEPT !.conf.s_Knowledge = TRUE]
    IN  IF FillParallel THEN st_nr6a ELSE st_nr5

\* The stage st_nr9 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nr9(st_nr6) ==
    LET st_nr9a == [st_nr6 EXCEPT !.conf.s_None = TRUE]
    IN  IF FillParallel THEN st_nr9a ELSE st_nr6

\* The stage st_nr10 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nr10(st_nr9) ==
    LET st_nr10a == [st_nr9 EXCEPT !.conf.s_Life = TRUE]
    IN  IF FillParallel THEN st_nr10a ELSE st_nr9

\* The stage st_nr11 of StartFrom.
\* @type: $fmachine => $fmachine;
StartFrom_nr11(st_nr10) ==
    LET st_nr11a == [st_nr10 EXCEPT !.conf.s_Member = TRUE]
    IN  st_nr11a

\* AppendixD.tla's StartFrom.
\* @type: $fmachine => $fresult;
StartFrom(m) ==
    LET st_b == [m EXCEPT !.phase = "loop"]
        st_bound == RunBlock("datamodel", st_b)
        st_nd1 == StartFrom_nd1(st_bound)
        st_nd2 == StartFrom_nd2(st_nd1)
        st_nd3 == StartFrom_nd3(st_nd2)
        st_nd6 == StartFrom_nd6(st_nd3)
        st_nd7 == StartFrom_nd7(st_nd6)
        st_nr5 == StartFrom_nr5(st_bound)
        st_nr6 == StartFrom_nr6(st_nr5)
        st_nr9 == StartFrom_nr9(st_nr6)
        st_nr10 == StartFrom_nr10(st_nr9)
        st_nr11 == StartFrom_nr11(st_nr10)
        st_entered == IF EntryOrder THEN st_nd7 ELSE st_nr11
        \* @type: Seq(Str);
        st_entrySeq == IF EntryOrder THEN <<"Member">> \o (IF FillParallel THEN <<"Life">> ELSE <<>>) \o (IF FillParallel THEN <<"None">> ELSE <<>>) \o (IF FillParallel THEN <<"Knowledge">> ELSE <<>>) \o (IF FillParallel THEN <<"Right">> ELSE <<>>) ELSE (IF FillParallel THEN <<"Right">> ELSE <<>>) \o (IF FillParallel THEN <<"Knowledge">> ELSE <<>>) \o (IF FillParallel THEN <<"None">> ELSE <<>>) \o (IF FillParallel THEN <<"Life">> ELSE <<>>) \o <<"Member">>
    IN  [m |-> st_entered,
        told |-> [NoTold EXCEPT !.fired = <<123>>, !.entered = st_entrySeq,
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
    IF active.s_NoWay THEN [Machine EXCEPT !.conf.s_NoWay = IF ExitOneByOne THEN FALSE ELSE @] ELSE Machine

\* The stage sp_xr2 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr2(sp_xr1) ==
    IF active.s_Waiting THEN [sp_xr1 EXCEPT !.conf.s_Waiting = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr1

\* The stage sp_xr3 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr3(sp_xr2) ==
    IF active.s_ToAsk THEN [sp_xr2 EXCEPT !.conf.s_ToAsk = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr2

\* The stage sp_xr4 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr4(sp_xr3) ==
    IF active.s_Awaited THEN [sp_xr3 EXCEPT !.conf.s_Awaited = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr3

\* The stage sp_xr5 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr5(sp_xr4) ==
    IF active.s_Right THEN [sp_xr4 EXCEPT !.conf.s_Right = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr4

\* The stage sp_xr6 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr6(sp_xr5) ==
    IF active.s_Knowledge THEN [sp_xr5 EXCEPT !.conf.s_Knowledge = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr5

\* The stage sp_xr7 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr7(sp_xr6) ==
    IF active.s_Doubt THEN [sp_xr6 EXCEPT !.conf.s_Doubt = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr6

\* The stage sp_xr8 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr8(sp_xr7) ==
    IF active.s_Here THEN [RunBlock("onexit Here", sp_xr7) EXCEPT !.conf.s_Here = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr7

\* The stage sp_xr9 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr9(sp_xr8) ==
    IF active.s_None THEN [sp_xr8 EXCEPT !.conf.s_None = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr8

\* The stage sp_xr10 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr10(sp_xr9) ==
    IF active.s_Life THEN [sp_xr9 EXCEPT !.conf.s_Life = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr9

\* The stage sp_xr11 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xr11(sp_xr10) ==
    IF active.s_Member THEN [sp_xr10 EXCEPT !.conf.s_Member = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xr10

\* The stage sp_xo1 of StopResult.
\* @type: $fmachine;
StopResult_xo1 ==
    IF active.s_Member THEN [Machine EXCEPT !.conf.s_Member = IF ExitOneByOne THEN FALSE ELSE @] ELSE Machine

\* The stage sp_xo2 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo2(sp_xo1) ==
    IF active.s_Life THEN [sp_xo1 EXCEPT !.conf.s_Life = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo1

\* The stage sp_xo3 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo3(sp_xo2) ==
    IF active.s_None THEN [sp_xo2 EXCEPT !.conf.s_None = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo2

\* The stage sp_xo4 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo4(sp_xo3) ==
    IF active.s_Here THEN [RunBlock("onexit Here", sp_xo3) EXCEPT !.conf.s_Here = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo3

\* The stage sp_xo5 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo5(sp_xo4) ==
    IF active.s_Doubt THEN [sp_xo4 EXCEPT !.conf.s_Doubt = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo4

\* The stage sp_xo6 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo6(sp_xo5) ==
    IF active.s_Knowledge THEN [sp_xo5 EXCEPT !.conf.s_Knowledge = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo5

\* The stage sp_xo7 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo7(sp_xo6) ==
    IF active.s_Right THEN [sp_xo6 EXCEPT !.conf.s_Right = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo6

\* The stage sp_xo8 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo8(sp_xo7) ==
    IF active.s_Awaited THEN [sp_xo7 EXCEPT !.conf.s_Awaited = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo7

\* The stage sp_xo9 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo9(sp_xo8) ==
    IF active.s_ToAsk THEN [sp_xo8 EXCEPT !.conf.s_ToAsk = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo8

\* The stage sp_xo10 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo10(sp_xo9) ==
    IF active.s_Waiting THEN [sp_xo9 EXCEPT !.conf.s_Waiting = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo9

\* The stage sp_xo11 of StopResult.
\* @type: $fmachine => $fmachine;
StopResult_xo11(sp_xo10) ==
    IF active.s_NoWay THEN [sp_xo10 EXCEPT !.conf.s_NoWay = IF ExitOneByOne THEN FALSE ELSE @] ELSE sp_xo10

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
        sp_stopped == IF ExitOrder THEN sp_xr11 ELSE sp_xo11
        \* @type: Seq(Str);
        sp_seq == IF ExitOrder THEN (IF active.s_NoWay THEN <<"NoWay">> ELSE <<>>) \o (IF active.s_Waiting THEN <<"Waiting">> ELSE <<>>) \o (IF active.s_ToAsk THEN <<"ToAsk">> ELSE <<>>) \o (IF active.s_Awaited THEN <<"Awaited">> ELSE <<>>) \o (IF active.s_Right THEN <<"Right">> ELSE <<>>) \o (IF active.s_Knowledge THEN <<"Knowledge">> ELSE <<>>) \o (IF active.s_Doubt THEN <<"Doubt">> ELSE <<>>) \o (IF active.s_Here THEN <<"Here">> ELSE <<>>) \o (IF active.s_None THEN <<"None">> ELSE <<>>) \o (IF active.s_Life THEN <<"Life">> ELSE <<>>) \o (IF active.s_Member THEN <<"Member">> ELSE <<>>) ELSE (IF active.s_Member THEN <<"Member">> ELSE <<>>) \o (IF active.s_Life THEN <<"Life">> ELSE <<>>) \o (IF active.s_None THEN <<"None">> ELSE <<>>) \o (IF active.s_Here THEN <<"Here">> ELSE <<>>) \o (IF active.s_Doubt THEN <<"Doubt">> ELSE <<>>) \o (IF active.s_Knowledge THEN <<"Knowledge">> ELSE <<>>) \o (IF active.s_Right THEN <<"Right">> ELSE <<>>) \o (IF active.s_Awaited THEN <<"Awaited">> ELSE <<>>) \o (IF active.s_ToAsk THEN <<"ToAsk">> ELSE <<>>) \o (IF active.s_Waiting THEN <<"Waiting">> ELSE <<>>) \o (IF active.s_NoWay THEN <<"NoWay">> ELSE <<>>)
    IN  [m |-> [sp_stopped EXCEPT !.conf = Inactive, !.phase = "end", !.inv = {}],
        told |-> [NoTold EXCEPT !.exited = sp_seq, !.called = sp_stopped.calls]]

\* AppendixD.tla's StopOutcome: the first top-level final state active.
\* @type: Str;
StopOutcome == None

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
    (active.s_Member \/ active.s_Life \/ active.s_None \/ active.s_Here \/ active.s_Doubt \/ active.s_Knowledge \/ active.s_Right \/ active.s_Awaited \/ active.s_ToAsk \/ active.s_Waiting \/ active.s_NoWay) => (IF active.s_Member THEN 1 ELSE 0) = 1
\* @type: Bool;
OneChildOfCompound ==
    /\ active.s_Life => (IF active.s_None THEN 1 ELSE 0) + (IF active.s_Here THEN 1 ELSE 0) + (IF active.s_Doubt THEN 1 ELSE 0) = 1
    /\ active.s_Knowledge => (IF active.s_Right THEN 1 ELSE 0) + (IF active.s_Awaited THEN 1 ELSE 0) + (IF active.s_ToAsk THEN 1 ELSE 0) + (IF active.s_Waiting THEN 1 ELSE 0) + (IF active.s_NoWay THEN 1 ELSE 0) = 1
\* @type: Bool;
EveryChildOfParallel ==
    /\ active.s_Member => (active.s_Life /\ active.s_Knowledge)
\* @type: Bool;
AncestorsClosed ==
    /\ active.s_Life => active.s_Member
    /\ active.s_None => active.s_Life
    /\ active.s_Here => active.s_Life
    /\ active.s_Doubt => active.s_Life
    /\ active.s_Knowledge => active.s_Member
    /\ active.s_Right => active.s_Knowledge
    /\ active.s_Awaited => active.s_Knowledge
    /\ active.s_ToAsk => active.s_Knowledge
    /\ active.s_Waiting => active.s_Knowledge
    /\ active.s_NoWay => active.s_Knowledge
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
FlatConfigurations == [s_Member: BOOLEAN, s_Life: BOOLEAN, s_None: BOOLEAN,
                       s_Here: BOOLEAN, s_Doubt: BOOLEAN, s_Knowledge: BOOLEAN,
                       s_Right: BOOLEAN, s_Awaited: BOOLEAN, s_ToAsk: BOOLEAN,
                       s_Waiting: BOOLEAN, s_NoWay: BOOLEAN]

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
    /\ DocEventOK(q.s2)
    /\ DocEventOK(q.s3)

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
    /\ PendingTyped(q.s3)
    /\ PendingTyped(q.s4)
    /\ PendingTyped(q.s5)
    /\ PendingTyped(q.s6)
    /\ PendingTyped(q.s7)
    /\ PendingTyped(q.s8)
    /\ PendingTyped(q.s9)
    /\ PendingTyped(q.s10)
    /\ PendingTyped(q.s11)
    /\ PendingTyped(q.s12)
    /\ PendingTyped(q.s13)
    /\ PendingTyped(q.s14)
    /\ PendingTyped(q.s15)
    /\ PendingTyped(q.s16)
    /\ PendingTyped(q.s17)
    /\ PendingTyped(q.s18)
    /\ PendingTyped(q.s19)
    /\ PendingTyped(q.s20)
    /\ PendingTyped(q.s21)
    /\ PendingTyped(q.s22)
    /\ PendingTyped(q.s23)
    /\ PendingTyped(q.s24)
    /\ PendingTyped(q.s25)
    /\ PendingTyped(q.s26)
    /\ PendingTyped(q.s27)
    /\ PendingTyped(q.s28)
    /\ PendingTyped(q.s29)
    /\ PendingTyped(q.s30)
    /\ PendingTyped(q.s31)
    /\ PendingTyped(q.s32)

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
TypedOutcome == outcome \in {None}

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
