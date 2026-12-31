------------------------- MODULE GroupMemberAsChart -------------------------
(***************************************************************************)
(* The chart of a group's member, sources/session/proposed/                *)
(* group_member.scxml, says what the model of one member says (level 2 of  *)
(* SCE ADR 0115, D2).                                                      *)
(*                                                                         *)
(* MemberChartFlat is the chart as SCE writes its model. The code is       *)
(* generated of the same document. GroupMemberKnowledge is written by hand *)
(* and holds the promises, beside every member, loss, cut and new life its *)
(* runs allow. Here each step of the asker is taken by both. The engine's  *)
(* part of the step says which events the chart is given, each duty the    *)
(* chart then calls is done to the row, and what comes of it is the row    *)
(* the other has (AsTheChart).                                             *)
(*                                                                         *)
(* Both are functions of the row and what the asker reads, so where the    *)
(* two agree at every step from every row that is reached, the chart       *)
(* reaches those rows and no others, and keeps what GroupMemberKnowledge   *)
(* is found to keep at the same constants. The parts are its own: with one *)
(* taken out of it, and the chart as it is, the two must differ.           *)
(*                                                                         *)
(* What stays outside: node.left, since a member here says nothing as it   *)
(* leaves, and the times, which are GroupAskBeat's. Two things of the      *)
(* design are not in the chart yet, and no run here has them: a member     *)
(* without the mark is asked about each token it says (ShownAsked), and    *)
(* one may say the number of its life (the class named).                   *)
(***************************************************************************)
EXTENDS GroupMemberKnowledge

\* The chart is only asked what comes of an event, so its variables stand for nothing here.
Chart == INSTANCE MemberChartFlat WITH
    Root <- "scxml",
    Outside <- {},
    MaxOutside <- 0,
    ArriveSettled <- TRUE,
    ExitOrder <- TRUE,
    EntryOrder <- TRUE,
    RemoveConflicts <- TRUE,
    EnterAncestors <- TRUE,
    FillParallel <- TRUE,
    RecordHistory <- TRUE,
    DeepHistory <- TRUE,
    DoneCompound <- TRUE,
    DoneParallel <- TRUE,
    RunToCompletion <- TRUE,
    ExitOneByOne <- TRUE,
    EntryUpToActive <- TRUE,
    HistoryEntryInactive <- TRUE,
    CallsComplete <- TRUE,
    CutToTLC <- TRUE,
    BoundInBytes <- TRUE,
    AdditionChecked <- TRUE,
    TruncatedQuotient <- TRUE,
    PutInPlace <- TRUE,
    WalkInPutOrder <- TRUE,
    FailureEndsBlock <- TRUE,
    QueueCapacity <- 2,
    DelayedCapacity <- 0,
    active <- 0,
    recorded <- 0,
    datamodel <- 0,
    internalQueue <- 0,
    externalQueue <- 0,
    delayed <- 0,
    currentEvent <- 0,
    phase <- "loop",
    told <- 0,
    arrived <- 0,
    outcome <- 0,
    invoking <- {},
    services <- 0,
    awaited <- 0

-----------------------------------------------------------------------------
\* The chart, given an event in the leaves a row says.

At(r) == [Chart!Unstarted EXCEPT
             !.phase = "loop",
             !.conf = [Chart!Inactive EXCEPT
                          !.s_Member = TRUE, !.s_Life = TRUE, !.s_Knowledge = TRUE,
                          !.s_None = (r.at = "none"),
                          !.s_Here = (r.at = "in"),
                          !.s_Doubt = (r.at = "doubt"),
                          !.s_Right = (r.state = "right"),
                          !.s_ToAsk = (r.state = "to ask"),
                          !.s_Waiting = (r.state = "waiting"),
                          !.s_NoWay = (r.state = "no way")]]

RECURSIVE Rest(_)
Rest(m) == IF Chart!MacrostepDone(m) THEN m ELSE Rest(Chart!NextInMacrostep(m).m)

Given(r, event) ==
    Rest(Chart!TakeEvent([At(r) EXCEPT !.event = Chart!Variant(event, Chart!UNIT)]).m)

\* It begins as a row that holds no node does.
ASSUME Chart!StartFrom(Chart!Unstarted).m.conf = At(NoRow).conf

-----------------------------------------------------------------------------
\* The duties the chart calls, each done to the row. said is the word read.

Quiet == [what |-> 0, id |-> 0]

Duty(r, name, said) ==
    CASE name = "Call_lines__unsure" -> [r EXCEPT !.sure = {}]
      [] name = "Call_doubt__life" ->
           [r EXCEPT !.sure = {}, !.former = r.lines,
                     !.older = IF r.proved THEN r.former ELSE @, !.proved = FALSE,
                     !.answers = FALSE, !.last = FALSE, !.late = FALSE, !.wants = 0,
                     !.once = FALSE, !.used = 0, !.since = 0]
      [] name = "Call_keep__former" ->
           [r EXCEPT !.former = r.older, !.older = {}, !.late = FALSE]
      [] name = "Call_say__ask" ->
           [r EXCEPT !.id = (@ % Ids) + 1, !.last = FALSE, !.used = @ + 1,
                     !.since = @ + 1]
      [] name = "Call_last__ask" -> [r EXCEPT !.last = TRUE]
      [] name = "Call_tell__held" -> [r EXCEPT !.told = @ \cup r.lines]
      [] name = "Call_stand__line" ->
           [r EXCEPT !.lines = @ \cup {said.what}, !.sure = @ \cup {said.what},
                     !.told = @ \cup {said.what}, !.former = @ \ {said.what},
                     !.older = @ \ {said.what},
                     !.answers = @ \/ (said.id # 0 /\ said.id = r.id)]
      [] name = "Call_end__line" ->
           [r EXCEPT !.lines = @ \ {said.what}, !.sure = @ \ {said.what},
                     !.told = @ \ {said.what}, !.former = @ \ {said.what},
                     !.older = @ \ {said.what}]
      [] name = "Call_sweep__unsure" ->
           LET gone == (r.lines \ Hidden) \ r.sure
           IN [r EXCEPT !.lines = @ \ gone, !.told = @ \ gone, !.former = @ \ gone,
                        !.older = @ \ gone, !.answers = TRUE, !.last = FALSE,
                        !.used = 0, !.since = 0]
      [] name = "Call_sweep__former" ->
           [r EXCEPT !.lines = @ \ r.former, !.sure = @ \ r.former, !.told = @ \ r.former,
                     !.former = {}, !.older = {}]
      [] name = "Call_drop__lines" -> [NoRow EXCEPT !.id = r.id]
      [] name = "Call_came" -> r
      [] name = "Call_went" -> [r EXCEPT !.told = {}]
      [] OTHER -> [r EXCEPT !.id = -1]  \* impossible: no row of the other has that id

RECURSIVE Done(_, _, _)
Done(r, calls, said) ==
    IF calls = <<>> THEN r
    ELSE Done(Duty(r, Chart!VariantTag(Head(calls)), said), Tail(calls), said)

\* What one event makes of the row.
After(r, event, said) ==
    LET m == Given(r, event)
    IN [Done(r, m.calls, said) EXCEPT
           !.at = CASE m.conf.s_None -> "none" [] m.conf.s_Here -> "in" [] OTHER -> "doubt",
           !.state = CASE m.conf.s_Right -> "right"
                       [] m.conf.s_ToAsk -> "to ask"
                       [] m.conf.s_Waiting -> "waiting"
                       [] OTHER -> "no way"]

RECURSIVE AfterAll(_, _, _)
AfterAll(r, events, said) ==
    IF events = <<>> THEN r ELSE AfterAll(After(r, Head(events), said), Tail(events), said)

Becomes(events, said) == AfterAll(row, events, said)

-----------------------------------------------------------------------------
\* The engine's part: the events of each thing that befalls a row, and what it writes of the row's
\* numbers.

\* A number that follows the one held, or, behind a JOIN that came late, the one held before.
Following(missing) ==
    (IF row.late THEN <<"Ev_former_2eback">> ELSE <<>>)
        \o (IF missing \/ (TwoPaths /\ row.at = "doubt") THEN <<"Ev_node_2emissed">>
            ELSE <<"Ev_node_2esame">>)

\* The word behind it. The end of an answer to another ask is given to no node.
Word ==
    CASE Front.kind \in {"token", "answer"} -> <<"Ev_word_2etoken">>
      [] Front.kind = "end" -> <<"Ev_word_2eend">>
      [] Front.id # row.id -> <<>>
      [] Front.kind = "final of second" \/ row.answers -> <<"Ev_final_2ewhole">>
      [] OTHER -> <<"Ev_final_2eunsure">>

ReadHeeded == row.at # "none" /\ (same \/ Alike)

JoinFollows == (same \/ (Alike /\ row.at # "none")) /\ spent' = spent

Window == IF (row.used >= Beat \/ row.last) /\ ~row.answers THEN <<"Ev_window_2elast">>
          ELSE <<"Ev_window_2eover">>

-----------------------------------------------------------------------------
AsTheChart ==
    [][/\ Read =>
            row' = IF ReadHeeded
                   THEN [Becomes(Following(Front.hole) \o Word,
                                 [what |-> Front.what, id |-> Front.id]) EXCEPT !.proved = TRUE]
                   ELSE row
       /\ ReadJoin =>
            row' = IF JoinFollows
                   THEN [Becomes(Following(gap /\ chan = <<>>), Quiet) EXCEPT !.proved = TRUE]
                   ELSE Becomes(<<"Ev_node_2eunknown">>, Quiet)
       /\ LateJoin => row' = [Becomes(<<"Ev_node_2eunknown">>, Quiet) EXCEPT
                                 !.late = row.proved \/ row.late]
       /\ EndElsewhere => row' = Becomes(<<"Ev_node_2emissed">>, Quiet)
       /\ AddressEnd =>
            row' = IF row.at = "in" THEN Becomes(<<"Ev_node_2emissed">>, Quiet) ELSE row
       /\ Ask => row' = Becomes(<<"Ev_ask_2edue">>, Quiet)
       /\ (WindowOver \/ WindowOverEarly) =>
            row' = [Becomes(Window, Quiet) EXCEPT !.last = FALSE]
       /\ BeatOver => row' = [row EXCEPT !.used = 0, !.since = 0]
       /\ FormerEnd => row' = Becomes(<<"Ev_former_2eover">>, Quiet)
       /\ (Suspect \/ LinkEnds) => row' = Becomes(<<"Ev_node_2esilent">>, Quiet)
       /\ GiveAway => row' = Becomes(<<"Ev_row_2etaken">>, Quiet)]_vars

=============================================================================
