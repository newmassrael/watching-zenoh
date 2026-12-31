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
(* The chart is told of a JOIN and of a frame by what the documents        *)
(* sources/algorithms/member_life.scxml and member_join.scxml make of      *)
(* their numbers. This module says which answers those are, and where a    *)
(* number may be read in two ways the chart must come to the one row by    *)
(* each (GoesOn).                                                          *)
(*                                                                         *)
(* What stays outside: node.left, since a member here says nothing as it   *)
(* leaves; a session none of whose subscribers hears tokens, and the lines *)
(* of what a member declares beside them; and the times, which are         *)
(* GroupAskBeat's, but for which of them the row waits for (DueOf). A      *)
(* frame from an address the member is not met at last says nothing of its *)
(* life, and the chart is given the word in it alone.                      *)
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
    QueueCapacity <- 3,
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
\* The chart, given an event in the leaves a row says, with the values the row has.

\* The asks of a beat, by the chart. A run may have a beat of fewer: the chart only adds one to its
\* count and asks whether it is less than this, so the count of a shorter beat starts higher.
Full == 4

\* Which event of its time the row waits for.
DueOf(r) == CASE r.at # "in" \/ r.state = "right" -> "none"
              [] r.state = "to ask" -> IF r.used < Beat THEN "ask" ELSE "beat"
              [] r.state = "waiting" -> "window"
              [] OTHER -> IF r.used = 0 THEN "none" ELSE "beat"

\* stale stands for what the chart keeps of a row that holds no node, which nothing reads, and
\* recent for a token that was said since the last JOIN and has ended, which the chart is not told.
Values(r, stale, recent) ==
    LET kept(value) == IF r.at = "none" THEN stale ELSE value
    IN [reads |-> stale, adrift |-> kept(r.adrift), named |-> kept(r.named),
        before |-> kept(r.before), proved |-> kept(r.proved), here |-> (r.at = "in"),
        answers |-> r.answers, wants |-> r.wants, asks |-> r.used + Full - Beat,
        last |-> r.last, recent |-> recent, said |-> FALSE, partial |-> FALSE,
        due |-> DueOf(r)]

\* What the chart may hold with the row.
Starts ==
    {[row |-> row, data |-> Values(row, stale, recent)] :
        stale \in (IF row.at = "none" THEN BOOLEAN ELSE {FALSE}),
        recent \in (IF row.named /\ row.recent = {} THEN BOOLEAN ELSE {row.recent # {}})}

At(k) == [Chart!Unstarted EXCEPT
             !.phase = "loop",
             !.data = k.data,
             !.conf = [Chart!Inactive EXCEPT
                          !.s_Member = TRUE, !.s_Life = TRUE, !.s_Knowledge = TRUE,
                          !.s_None = (k.row.at = "none"),
                          !.s_Here = (k.row.at = "in"),
                          !.s_Doubt = (k.row.at = "doubt"),
                          !.s_Right = (k.row.state = "right"),
                          !.s_ToAsk = (k.row.state = "to ask"),
                          !.s_Waiting = (k.row.state = "waiting"),
                          !.s_NoWay = (k.row.state = "no way")]]

RECURSIVE Rest(_)
Rest(m) == IF Chart!MacrostepDone(m) THEN m ELSE Rest(Chart!NextInMacrostep(m).m)

Given(k, event) == Rest(Chart!TakeEvent([At(k) EXCEPT !.event = event]).m)

\* It begins as a row that holds no node does.
ASSUME LET begun == Chart!StartFrom(Chart!Unstarted).m
           none == Values(NoRow, FALSE, FALSE)
       IN /\ begun.conf = At([row |-> NoRow, data |-> none]).conf
          /\ begun.data = [none EXCEPT !.asks = 0]

-----------------------------------------------------------------------------
\* The duties the chart calls, each done to the row. what is the token of the word read.

Duty(r, name, what) ==
    CASE name = "Call_lines__unsure" -> [r EXCEPT !.sure = {}]
      [] name = "Call_doubt__life" ->
           [r EXCEPT !.sure = {}, !.former = r.lines, !.older = r.former, !.recent = {},
                     !.kept = {}, !.late = FALSE, !.short = FALSE, !.since = 0]
      [] name = "Call_doubt__life__again" ->
           [r EXCEPT !.sure = {}, !.former = r.lines, !.recent = {}, !.kept = {},
                     !.late = FALSE, !.short = FALSE, !.since = 0]
      [] name = "Call_keep__former" ->
           [r EXCEPT !.former = r.older, !.older = {}, !.late = FALSE, !.short = FALSE]
      [] name = "Call_end__life" ->
           LET unsure == (r.recent \cap r.told) \ Hidden
           IN [r EXCEPT !.lines = unsure, !.told = @ \cap unsure, !.sure = {}, !.former = {},
                        !.older = {}, !.kept = unsure, !.recent = {}, !.late = FALSE,
                        !.short = FALSE, !.since = 0]
      [] name = "Call_settle__lines" -> [r EXCEPT !.recent = {}]
      [] name = "Call_say__ask" -> [r EXCEPT !.id = (@ % Ids) + 1, !.since = @ + 1]
      [] name = "Call_tell__held" -> [r EXCEPT !.told = @ \cup r.lines]
      [] name = "Call_stand__line" ->
           [r EXCEPT !.lines = @ \cup {what}, !.sure = @ \cup {what}, !.told = @ \cup {what},
                     !.former = @ \ {what}, !.older = @ \ {what},
                     !.recent = IF r.named THEN @ \cup {what} ELSE @]
      [] name = "Call_end__line" ->
           [r EXCEPT !.lines = @ \ {what}, !.sure = @ \ {what}, !.told = @ \ {what},
                     !.former = @ \ {what}, !.older = @ \ {what}, !.recent = @ \ {what}]
      [] name = "Call_sweep__unsure" ->
           LET gone == (r.lines \ Hidden) \ r.sure
           IN [r EXCEPT !.lines = @ \ gone, !.told = @ \ gone, !.former = @ \ gone,
                        !.older = @ \ gone, !.kept = @ \ gone, !.since = 0]
      [] name = "Call_sweep__former" ->
           [r EXCEPT !.lines = @ \ r.former, !.sure = @ \ r.former, !.told = @ \ r.former,
                     !.former = {}, !.older = {}]
      [] name = "Call_drop__lines" -> [NoRow EXCEPT !.id = r.id]
      [] name = "Call_came" -> r
      [] name = "Call_went" -> [r EXCEPT !.told = {}]
      [] OTHER -> [r EXCEPT !.id = -1]  \* impossible: no row of the other has that id

RECURSIVE Done(_, _, _)
Done(r, calls, what) ==
    IF calls = <<>> THEN r
    ELSE Done(Duty(r, Chart!VariantTag(Head(calls)), what), Tail(calls), what)

\* What one event makes of the row, and of the chart's values.
After(k, event, what) ==
    LET m == Given(k, event)
        at == CASE m.conf.s_None -> "none" [] m.conf.s_Here -> "in" [] OTHER -> "doubt"
        done == [Done(k.row, m.calls, what) EXCEPT
                    !.at = at,
                    !.state = CASE m.conf.s_Right -> "right"
                                [] m.conf.s_ToAsk -> "to ask"
                                [] m.conf.s_Waiting -> "waiting"
                                [] OTHER -> "no way",
                    !.answers = m.data.answers, !.wants = m.data.wants, !.last = m.data.last,
                    !.used = IF m.data.asks = 0 THEN 0 ELSE m.data.asks - (Full - Beat)]
    IN [data |-> m.data,
        row |-> IF at = "none" THEN done
                ELSE [done EXCEPT !.named = m.data.named, !.before = m.data.before,
                                  !.adrift = m.data.adrift, !.proved = m.data.proved]]

\* The row the other has, and the chart knows of each token said since the last JOIN and says which
\* time the row waits for.
Comes(k, r) == /\ k.row = r
               /\ r.at # "none" /\ r.recent # {} => k.data.recent
               /\ k.data.due = DueOf(r)

-----------------------------------------------------------------------------
\* The engine's part: the events of each thing that befalls a row.

Plain(tag) == Chart!Variant(tag, Chart!UNIT)

\* What a number says of the life held, and of the one held before the JOIN that one is of.
Reading(life, was) == [life |-> life, was |-> was, far |-> TwoPaths]

JoinOf(reading) == Chart!Variant("Ev_node_2ejoin", reading)
FrameOf(reading) == Chart!Variant("Ev_node_2eframe", reading)

\* The readings of a number that follows the one the member said last, with some missing before it
\* or none. Behind a JOIN that came late it is past the number of that one: by how much says whether
\* it is near, and the number held before the JOIN says what is missing.
GoesOn(missing) ==
    IF row.late
    THEN {Reading(life, IF missing THEN "same_missed" ELSE "same") :
             life \in {"same_missed", "unknown"}}
    ELSE {Reading(IF missing \/ row.short THEN "same_missed" ELSE "same", "unknown")}

\* The word behind a frame. An ask of this asker has an id.
Word ==
    LET ours == Front.id # 0 /\ Front.id = row.id
        token(answers) == Chart!Variant("Ev_word_2etoken", [ours |-> answers, heard |-> TRUE])
        final(again) == Chart!Variant("Ev_answer_2eend", [ours |-> ours, again |-> again,
                                                          rest |-> FALSE, alone |-> FALSE])
    IN CASE Front.kind = "token" -> token(FALSE)
         [] Front.kind = "answer" -> token(ours)
         [] Front.kind = "end" -> Chart!Variant("Ev_word_2eend", [here |-> TRUE])
         [] Front.kind = "final of first" -> final(FALSE)
         [] OTHER -> final(TRUE)

\* A frame the chart reads hands on the word in it.
Heard(k, reading, word, what) ==
    LET known == After(k, FrameOf(reading), what)
    IN IF known.data.reads THEN After(known, word, what) ELSE known

\* The number held is the member's last again.
Level(k) == [k EXCEPT !.row.short = FALSE]

ReadsAs ==
    \A k \in Starts :
        IF row.at = "none" THEN row' = row
        ELSE IF ~same /\ ~Alike
        THEN Comes(Heard(k, Reading("unknown", "unknown"), Word, Front.what), row')
        ELSE \A reading \in GoesOn(Front.hole) :
                 Comes(Level(Heard(k, reading, Word, Front.what)), row')

\* The one event, whatever the chart held with the row.
Told(event) == \A k \in Starts : Comes(After(k, event, 0), row')

Joined(life) == Told(JoinOf(Reading(life, "unknown")))

\* Of a member that says the number of its life, the count and the number speak of the life held.
CountsAs ==
    IF ~row.named THEN Joined("unknown_named")
    ELSE IF ~same THEN Joined("other")
    ELSE IF /\ behind \/ (missed /\ chan = <<>>) \/ raised = "raised"
            /\ spent'.lags = spent.lags
    THEN Joined("same_missed")
    ELSE IF gap /\ chan = <<>> THEN Joined("same_skipped")
    ELSE Joined("same")

JoinsAs ==
    IF class = "named" THEN CountsAs
    ELSE IF ~row.named /\ (same \/ (Alike /\ row.at # "none")) /\ spent'.fars = spent.fars
    THEN \A k \in Starts, reading \in GoesOn(gap /\ chan = <<>>) :
             Comes(Level(After(k, JoinOf(reading), 0)), row')
    ELSE Joined("unknown")

\* The number of a JOIN that came late is behind the one held, or, where the one held is of another
\* that did, may go on from it.
LateAs ==
    \/ \A k \in Starts :
          LET doubted == After(k, JoinOf(Reading("unknown", "unknown")), 0)
              late == row.proved \/ row.late
          IN Comes([doubted EXCEPT !.row.late = late, !.row.short = ~late], row')
    \/ /\ row.late
       /\ Joined("same") \/ Joined("same_missed")

BehindAs ==
    \/ Joined("before")
    \/ \A k \in Starts, life \in {"same_missed", "unknown"} :
          Comes(Heard(k, Reading(life, "unknown"),
                      Chart!Variant("Ev_word_2eend", [here |-> TRUE]), 0), row')

-----------------------------------------------------------------------------
AsTheChart ==
    [][/\ Read => ReadsAs
       /\ ReadJoin => JoinsAs
       /\ LateJoin => LateAs
       /\ BehindItsLife => BehindAs
       /\ EndElsewhere => Told(Chart!Variant("Ev_word_2eend", [here |-> FALSE]))
       /\ AddressEnd => IF row.at = "none" THEN row' = row ELSE Told(Plain("Ev_node_2ehole"))
       /\ Ask => Told(Plain("Ev_ask_2edue"))
       /\ (WindowOver \/ WindowOverEarly) => Told(Plain("Ev_window_2eover"))
       /\ BeatOver =>
            \A k \in Starts :
                Comes([After(k, Plain("Ev_beat_2eover"), 0) EXCEPT !.row.since = 0], row')
       /\ FormerEnd => Told(Plain("Ev_former_2eover"))
       /\ (Suspect \/ LinkEnds) => Told(Plain("Ev_node_2esilent"))
       /\ GiveAway => Told(Plain("Ev_row_2etaken"))]_vars

=============================================================================
