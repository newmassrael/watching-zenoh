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
(* leaves; the lines of what a member declares beside its tokens, and the  *)
(* end of the answer that is of them where the ask was for its tokens too; *)
(* and the times, which are GroupAskBeat's, but for which of them the row  *)
(* waits for (DueOf), and when the lease of the lines of a life before     *)
(* runs, which the engine keeps. A frame from an address the member is not *)
(* met at last says nothing of its life, and the chart is given the word   *)
(* in it alone.                                                            *)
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

\* The asks of a beat, by the chart. A run may have a beat of two: the chart only adds one to its
\* count and asks whether it is less than this, so the count of a shorter beat starts higher. The
\* chart sets it to none, and to one where a subscriber's ask is the first of a beat, which in a beat
\* of three would read as another count.
Full == 4
ASSUME Beat \in {2, 4}

\* The asks past the beat the chart counts, as the time between them is reckoned by them. The row has one
\* count for all of them.
Extra(r) == IF BacksOff /\ r.answers /\ r.used = Beat THEN 0..3 ELSE {0}

\* Which event of its time the row waits for.
DueOf(r) == CASE r.at # "in" \/ r.state = "right" -> "none"
              [] r.state = "to ask" -> IF r.used < Beat THEN "ask" ELSE "beat"
              [] r.state \in {"waiting", "awaited"} -> "window"
              [] OTHER -> IF r.again THEN "ask" ELSE IF r.used = 0 THEN "none" ELSE "beat"

\* stale stands for what the chart keeps of a row that holds no node, which nothing reads.
Values(r, stale, extra) ==
    LET kept(value) == IF r.at = "none" THEN stale ELSE value
    IN [reads |-> stale, adrift |-> kept(r.adrift), named |-> kept(r.named),
        before |-> kept(r.before), proved |-> kept(r.proved), here |-> (r.at = "in"),
        answers |-> r.answers, asks |-> r.used + Full - Beat + extra,
        last |-> r.last, recent |-> r.talked, said |-> r.said, partial |-> r.partial,
        missing |-> r.missing, tokens |-> r.tokens, owed |-> r.owed, apart |-> r.apart,
        doubted |-> r.doubted,
        due |-> DueOf(r)]

\* What the chart may hold with the row.
Starts == {[row |-> row, data |-> Values(row, stale, extra)] :
              stale \in (IF row.at = "none" THEN BOOLEAN ELSE {FALSE}), extra \in Extra(row)}

At(k) == [Chart!Unstarted EXCEPT
             !.phase = "loop",
             !.data = k.data,
             !.conf = [Chart!Inactive EXCEPT
                          !.s_Member = TRUE, !.s_Life = TRUE, !.s_Knowledge = TRUE,
                          !.s_None = (k.row.at = "none"),
                          !.s_Here = (k.row.at = "in"),
                          !.s_Doubt = (k.row.at = "doubt"),
                          !.s_Right = (k.row.state = "right"),
                          !.s_Awaited = (k.row.state = "awaited"),
                          !.s_ToAsk = (k.row.state = "to ask"),
                          !.s_Waiting = (k.row.state = "waiting"),
                          !.s_NoWay = (k.row.state = "no way")]]

RECURSIVE Rest(_)
Rest(m) == IF Chart!MacrostepDone(m) THEN m ELSE Rest(Chart!NextInMacrostep(m).m)

Given(k, event) == Rest(Chart!TakeEvent([At(k) EXCEPT !.event = event]).m)

\* It begins as a row that holds no node does.
ASSUME LET begun == Chart!StartFrom(Chart!Unstarted).m
           none == Values(NoRow, FALSE, 0)
       IN /\ begun.conf = At([row |-> NoRow, data |-> none]).conf
          /\ begun.data = [none EXCEPT !.asks = 0]

-----------------------------------------------------------------------------
\* The duties the chart calls, each done to the row. what is the token of the word read, and tokens
\* whether an ask that goes out is for the tokens too.

Duty(r, name, what, tokens) ==
    CASE name = "Call_lines__unsure" -> [r EXCEPT !.sure = {}]
      [] name = "Call_doubt__life" ->
           [r EXCEPT !.sure = {}, !.former = r.lines, !.older = r.former, !.recent = {},
                     !.kept = {}, !.late = FALSE, !.short = FALSE, !.leased = TRUE]
      [] name = "Call_doubt__life__again" ->
           [r EXCEPT !.sure = {}, !.former = r.lines, !.recent = {}, !.kept = {},
                     !.late = FALSE, !.short = FALSE]
      [] name = "Call_lease__lines" -> [r EXCEPT !.leased = TRUE]
      [] name = "Call_keep__former" ->
           [r EXCEPT !.former = r.older, !.late = FALSE, !.short = FALSE]
      [] name = "Call_end__life" ->
           LET unsure == (r.recent \cap r.told) \ Hidden
           IN [r EXCEPT !.lines = unsure, !.told = @ \cap unsure, !.sure = {}, !.former = {},
                        !.older = {}, !.kept = unsure, !.recent = {}, !.old = {},
                        !.late = FALSE, !.short = FALSE]
      [] name = "Call_settle__lines" -> [r EXCEPT !.recent = {}]
      [] name = "Call_say__ask" ->
           [r EXCEPT !.id = (@ % Ids) + 1,
                     !.asked = IF tokens /\ ~deaf THEN r.lines \ Hidden ELSE {}]
      [] name = "Call_tell__held" -> [r EXCEPT !.told = @ \cup (r.lines \ r.old)]
      [] name \in {"Call_stand__line", "Call_stand__old"} ->
           LET untold == name = "Call_stand__old" /\ wanted = {} /\ what \notin r.told
           IN [r EXCEPT !.lines = @ \cup {what}, !.sure = @ \cup {what},
                        !.told = IF untold THEN @ ELSE @ \cup {what},
                        !.old = IF untold THEN @ \cup {what} ELSE @ \ {what},
                        !.former = @ \ {what}, !.older = @ \ {what}, !.asked = @ \ {what},
                        !.recent = IF r.named THEN @ \cup {what} ELSE @]
      [] name = "Call_end__line" -> Ends(r, what)
      [] name = "Call_sweep__asked" ->
           [Less(r, r.asked) EXCEPT !.kept = @ \ r.asked, !.recent = @ \ r.asked]
      [] name = "Call_sweep__former" ->
           [Less(r, r.former) EXCEPT !.former = {}, !.older = {}, !.leased = FALSE]
      [] name = "Call_drop__lines" -> [NoRow EXCEPT !.id = r.id]
      [] name \in {"Call_came", "Call_await__end", "Call_sweep__rest", "Call_count__lines"} -> r
      [] name = "Call_went" -> [r EXCEPT !.told = {}]
      [] OTHER -> [r EXCEPT !.id = -1]  \* impossible: no row of the other has that id

RECURSIVE Done(_, _, _, _)
Done(r, calls, what, tokens) ==
    LET is(n, name) == Len(calls) >= n /\ Chart!VariantTag(calls[n]) = name
        former == is(1, "Call_stand__former")
        both == former /\ is(2, "Call_stand__old")  \* one line is both
    IN IF calls = <<>> THEN r
       ELSE IF former
       THEN Done(OfBefore(r, what, both), IF both THEN Tail(Tail(calls)) ELSE Tail(calls),
                 what, tokens)
       ELSE Done(Duty(r, Chart!VariantTag(Head(calls)), what, tokens), Tail(calls), what, tokens)

\* What one event makes of the row, and of the chart's values.
After(k, event, what) ==
    LET m == Given(k, event)
        at == CASE m.conf.s_None -> "none" [] m.conf.s_Here -> "in" [] OTHER -> "doubt"
        state == CASE m.conf.s_Right -> "right"
                   [] m.conf.s_Awaited -> "awaited"
                   [] m.conf.s_ToAsk -> "to ask"
                   [] m.conf.s_Waiting -> "waiting"
                   [] OTHER -> "no way"
        done == [Done(k.row, m.calls, what, m.data.tokens) EXCEPT
                    !.at = at, !.state = state,
                    !.asked = IF state \in {"waiting", "no way"} THEN @ ELSE {},
                    !.answers = m.data.answers, !.last = m.data.last, !.talked = m.data.recent,
                    !.said = m.data.said, !.partial = m.data.partial,
                    !.missing = m.data.missing, !.tokens = m.data.tokens, !.owed = m.data.owed,
                    !.doubted = m.data.doubted, !.apart = m.data.apart,
                    !.again = (state = "no way" /\ m.data.due = "ask"),
                    !.used = IF m.data.asks < 2 THEN m.data.asks
                             ELSE IF m.data.asks > Full THEN Beat
                             ELSE m.data.asks - (Full - Beat)]
    IN [data |-> m.data,
        row |-> IF at = "none" THEN done
                ELSE [done EXCEPT !.named = m.data.named, !.before = m.data.before,
                                  !.adrift = m.data.adrift, !.proved = m.data.proved]]

\* The row the other has, and the chart says which time the row waits for. How many asks went out
\* since a whole answer is a history of the model's. Lines the other has end with a lease have one here;
\* one that runs with no such line ends none.
Comes(k, r) ==
    /\ [k.row EXCEPT !.since = r.since, !.leased = r.leased] = r
    /\ r.leased /\ r.former # {} => k.row.leased
    /\ k.data.due = DueOf(r)

-----------------------------------------------------------------------------
\* The engine's part: the events of each thing that befalls a row.

Plain(tag) == Chart!Variant(tag, Chart!UNIT)

\* What a number says of the life held, and of the one held before the JOIN that one is of.
Reading(life, was) == [life |-> life, was |-> was, far |-> TwoPaths]

\* first is whether the JOIN says the first number there is, and begins whether it says that a life
\* begins with it.
JoinSays(reading, first, begins) ==
    Chart!Variant("Ev_node_2ejoin",
                  [life |-> reading.life, was |-> reading.was, far |-> reading.far,
                   first |-> first, begins |-> begins, stood |-> young,
                   awaited |-> (wanted # {})])
JoinOf(reading, first) == JoinSays(reading, first, FALSE)
FrameOf(reading) == Chart!Variant("Ev_node_2eframe", reading)

\* The readings of a number that follows the one the member said last, with some missing before it
\* or none. Behind a JOIN that came late it is past the number of that one: by how much says whether
\* it is near, and the number held before the JOIN says what is missing.
GoesOn(missing) ==
    IF row.late
    THEN {Reading(life, IF missing THEN "same_missed" ELSE "same") :
             life \in {"same_missed", "unknown"}}
    ELSE {Reading(IF missing \/ row.short THEN "same_missed" ELSE "same", "unknown")}

\* here is whether it came by the address the member was met at last.
Token(ours, asked, here) ==
    Chart!Variant("Ev_word_2etoken", [ours |-> ours, asked |-> asked, here |-> here])
EndWord(here) == Chart!Variant("Ev_word_2eend", [here |-> here])

\* The word behind a frame. An ask of this asker has an id no greater than Ids, and that of another
\* node none.
Word(here) ==
    LET ours == Front.id # 0 /\ Front.id = row.id
        final(again, rest, held) ==
            Chart!Variant("Ev_answer_2eend", [ours |-> ours, again |-> again, rest |-> rest,
                                              alone |-> rest, held |-> held])
    IN CASE Front.kind \in {"token", "again"} -> Token(FALSE, FALSE, here)
         [] Front.kind = "answer" -> Token(ours, TRUE, here)
         [] Front.kind = "end" -> EndWord(here)
         [] Front.kind = "final of rest" -> final(FALSE, TRUE, FALSE)
         [] Front.kind = "final of first" -> final(FALSE, FALSE, Front.id > Ids)
         \* The end of an ask of the first part is the end of that part as the last of them is.
         [] Front.kind = "final of some" ->
              Chart!Variant("Ev_answer_2eend", [ours |-> FALSE, again |-> FALSE, rest |-> FALSE,
                                                alone |-> FALSE, held |-> FALSE])
         [] OTHER -> final(TRUE, FALSE, FALSE)

\* A frame the chart reads hands on the word in it.
Heard(k, reading, word, what) ==
    LET known == After(k, FrameOf(reading), what)
    IN IF known.data.reads THEN After(known, word, what) ELSE known

\* The number held is the member's last again.
Level(k) == [k EXCEPT !.row.short = FALSE]

ReadsAs ==
    LET word == IF spent'.keys # spent.keys THEN Plain("Ev_word_2eunread") ELSE Word(TRUE)
    IN \A k \in Starts :
           IF row.at = "none" THEN row' = row
           ELSE IF ~same /\ ~Alike
           THEN Comes(Heard(k, Reading("unknown", "unknown"), word, Front.what), row')
           ELSE \A reading \in GoesOn(Front.hole) :
                    Comes(Level(Heard(k, reading, word, Front.what)), row')

\* A word by another address than the member was met at last, with what it says of token what.
Elsewhere(word, what) == \A k \in Starts : Comes(After(k, word, what), row')

\* The one event, whatever the chart held with the row.
Told(event) == \A k \in Starts : Comes(After(k, event, 0), row')

Joined(life, first) == Told(JoinOf(Reading(life, "unknown"), first))

\* Of a member that says the number of its life, the count and the number speak of the life held.
CountsAs ==
    LET lags == spent'.lags # spent.lags
    IN IF ~row.named THEN Joined("unknown_named", First)
       ELSE IF ~same THEN Joined("other", First)
       ELSE IF Ahead + (IF raised = "raised" THEN 1 ELSE 0) # (IF lags THEN 1 ELSE 0)
       THEN Joined("same_missed", First)
       ELSE IF gap /\ chan = <<>> THEN Joined("same_skipped", First)
       ELSE Joined("same", First)

JoinsAs ==
    IF Numbered(class) THEN CountsAs
    ELSE IF ~row.named /\ (same \/ (Alike /\ row.at # "none")) /\ spent'.fars = spent.fars
    THEN \A k \in Starts, reading \in GoesOn(gap /\ chan = <<>>) :
             Comes(Level(After(k, JoinOf(reading, First), 0)), row')
    ELSE Joined("unknown", First)

\* The JOIN a life begins with. How late it came is the model's to say, as below.
OpensAs ==
    LET life == IF ~Numbered(class) THEN "unknown"
                ELSE IF row.named THEN "other" ELSE "unknown_named"
    IN \A k \in Starts, reading \in (IF row.at # "none" /\ StatesNext THEN GoesOn(FALSE)
                                     ELSE {Reading(life, "unknown")}) :
           Comes([After(k, JoinSays(reading, TRUE, TRUE), 0) EXCEPT !.row.late = row'.late,
                                                                    !.row.short = row'.short],
                 row')

\* The number of a JOIN that came late is behind the one held, or, where the one held is of another
\* that did, may go on from it. One of a node no row is of is the first it is met by.
LateAs ==
    LET unknown(k, first) == After(k, JoinOf(Reading("unknown", "unknown"), first), 0)
        late == row.proved \/ row.late
    IN IF row.at = "none"
       THEN \E first \in BOOLEAN : \A k \in Starts :
                Comes([unknown(k, first) EXCEPT !.row.short = TRUE], row')
       ELSE \/ \E first \in BOOLEAN : \A k \in Starts :
                   Comes([unknown(k, first) EXCEPT !.row.late = late, !.row.short = ~late], row')
            \/ /\ row.late
               /\ Joined("same", FALSE) \/ Joined("same_missed", FALSE)

\* A JOIN by the other address of a member that counts apart at each: of the numbers held where it was
\* met last it says nothing, and it goes on from those held there.
AsideAs == Told(JoinOf(Reading("unknown", IF row.short THEN "same_missed" ELSE "same"), FALSE))

BehindAs ==
    \/ Joined("before", FALSE)
    \/ \A k \in Starts, life \in {"same_missed", "unknown"} :
          Comes(Heard(k, Reading(life, "unknown"), EndWord(TRUE), 0), row')

\* A subscriber that begins is told of what the copy holds by the engine, as it is declared.
SubscribesAs ==
    \A k \in Starts :
        LET shown == [k EXCEPT !.row.old = {},
                               !.row.told = IF row.at = "in" THEN @ \cup row.lines ELSE @]
        IN Comes(After(shown, Chart!Variant("Ev_tokens_2eheard", [stand |-> TRUE]), 0), row')

-----------------------------------------------------------------------------
AsTheChart ==
    [][/\ Read => ReadsAs
       /\ ReadJoin => JoinsAs
       /\ LateJoin => LateAs
       /\ JoinAside => AsideAs
       /\ ReadOpening => OpensAs
       /\ BehindItsLife => BehindAs
       /\ ReadElsewhere => Elsewhere(Word(FALSE), Front.what)
       /\ SaidElsewhere => \E i \in Tokens, asked \in BOOLEAN :
                               Elsewhere(Token(FALSE, asked, FALSE), i)
       /\ EndElsewhere => Told(EndWord(FALSE))
       /\ AddressEnd => IF row.at = "none" THEN row' = row
                         ELSE Told(Chart!Variant("Ev_address_2eover",
                                                 [here |-> (spent'.here # spent.here)]))
       /\ HoleBeside => Told(Plain("Ev_node_2ehole"))
       /\ Ask => Told(Plain("Ev_ask_2edue"))
       /\ (WindowOver \/ WindowOverEarly) => Told(Plain("Ev_window_2eover"))
       /\ BeatOver => Told(Plain("Ev_beat_2eover"))
       /\ FormerEnd => Told(Plain("Ev_former_2eover"))
       /\ (Suspect \/ LinkEnds) => Told(Plain("Ev_node_2esilent"))
       /\ GiveAway => Told(Plain("Ev_row_2etaken"))
       /\ Hears => Told(Chart!Variant("Ev_tokens_2eheard", [stand |-> FALSE]))
       /\ Subscribes => SubscribesAs]_vars

=============================================================================
