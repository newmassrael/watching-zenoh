------------------------ MODULE GroupMemberKnowledge ------------------------
(***************************************************************************)
(* What a node of a group knows of the tokens of one other, and how it     *)
(* keeps that true (level 2 of SCE ADR 0115, D2). A design: no build holds *)
(* it whole yet.                                                           *)
(*                                                                         *)
(* The other node, the MEMBER, has one state, the tokens it declares, and  *)
(* says each change of it once, by number: its record. The ASKER holds a   *)
(* copy. A number missing in the record means the copy may be behind, so   *)
(* the asker asks and the member answers with the state it is in. What the *)
(* asker holds is one ROW:                                                 *)
(*   at      whether the member stands: none (no row), in (heard within    *)
(*           its lease), doubt (its lease ran out or the link was lost;    *)
(*           its tokens were told gone, and the row is kept)               *)
(*   state   whether the copy is right: right, awaited (the answer to an   *)
(*           ask of a subscriber's is), to ask, waiting (for the answer to *)
(*           its last ask), no way (it gave no whole answer in time)       *)
(*   lines   the tokens of the copy, sure those of them the member said    *)
(*           since a word of its was last missed, asked those the ask that *)
(*           is out may end, former those of a life that may be over, told *)
(*           those the program was told stand, old those it was not told   *)
(*           of since they may have stood before the session               *)
(* The first is moved by what is heard of the member, and gives the second *)
(* the events a hole, the same life back, a life unknown and another life. *)
(*                                                                         *)
(* An ask is one datagram of two parts. The first asks for the tokens that *)
(* stand under a key the asker declares in the same datagram, which every  *)
(* node that answers tokens at all answers; the second is an Interest of   *)
(* the future alone, which a node that knows this protocol answers as well.*)
(* A Final of the second is always whole. One of the first says nothing of *)
(* whose it is: a member that ended every token and one that never says    *)
(* them to an ask send the same bytes. What tells them apart was heard     *)
(* before: the member said a token in an answer to this asker's own form   *)
(* of ask, in this life (answers). A Final of a member without that mark   *)
(* ends nothing, and its tokens end with it. A token under the id of an    *)
(* ask of another form is no mark, since a node that shares a list of key  *)
(* numbers says its tokens to one that names no key. A whole answer ends   *)
(* what it left out; no other word of an answer ends anything.             *)
(*                                                                         *)
(* An ask is made where a word may be missing: at a hole, of a member that *)
(* said something before it was met, of a life doubted that goes on, and   *)
(* where the answer to a subscriber's ask did not end. To learn what a     *)
(* member does with one it is not: nodes of zenoh-pico pay for each        *)
(* (GroupAskAlike). So a token of a member without the mark whose end was  *)
(* lost stands till that life ends (Buried).                               *)
(*                                                                         *)
(* An ask is made again by one beat for the member, of Beat asks. A hole   *)
(* does not set the beat back: a whole answer does, the end of the lease   *)
(* it began in, and the first word of another life. A member known to      *)
(* answer whole is asked on past its beat, further apart each time as      *)
(* GroupAskBeat says, and another beat begins for it only where something  *)
(* is missing anew.                                                        *)
(*                                                                         *)
(* Of a member that was there before the session the asker holds what it   *)
(* heard since (partial). A subscriber that begins and wants the tokens    *)
(* that stand asks the group itself, and the member owes it the end of an  *)
(* answer (owed); one that wants none is told of none that stood before.   *)
(* While no subscriber hears tokens (deaf) an ask is for none.             *)
(*                                                                         *)
(* A life is one session of the member. Cut off, it joins again in the     *)
(* same life (Rejoin): its numbers and its count go on, and it says each   *)
(* token it holds again. The count is of the words it says unasked, those  *)
(* included and those no link took, so two counts that are one say that    *)
(* the copy is the member's (CountTells). One that starts anew (Restart)   *)
(* is another life.                                                        *)
(*                                                                         *)
(* A member of any class may be there, and no step of the asker reads the  *)
(* class: it reads what came.                                              *)
(*   both    answers both parts                                            *)
(*   pico    answers the first with its tokens, as zenoh-pico does         *)
(*   final   holds tokens and answers the first with a Final alone         *)
(*   mute    says nothing to an ask                                        *)
(*   named   as both, and says in each JOIN the number of its life and how *)
(*     many words of its tokens it said unasked                            *)
(*   full    says the same in its JOINs, and nothing to an ask: its table  *)
(*     has no row for the asker, and may have one at any time (GetsRoom)   *)
(*                                                                         *)
(* Each constant that is a part of the protocol can be switched off, and   *)
(* TLC must then find a violation.                                         *)
(*                                                                         *)
(* Taken as given:                                                         *)
(*   One path keeps its order and loses any datagram; one that comes late  *)
(*     is dropped by its number, as lost, but for a JOIN (Lates) and what  *)
(*     the life before said (Ghosts). What is lost is lost as it is said   *)
(*     here: the asker sees no difference.                                 *)
(*   The member says the next number of its channel in a JOIN, again and   *)
(*     again, and what one life said has come or is lost before the next   *)
(*     says its first word, but for what a run gives (Ghosts).             *)
(*   The number a member gives a key may be lost ahead of a token on it    *)
(*     (Unkeyed).                                                          *)
(*   A node of this design says as it begins a life, in one datagram with  *)
(*     its first JOIN and ahead of all else, that what was heard of it     *)
(*     before is over, and no other JOIN of it does (Opens). That datagram *)
(*     may be lost, or come behind what was said after it (Behinds): but,  *)
(*     as any JOIN, not of a node that says the number of its life.        *)
(*   A node says the number of its life in every JOIN or in none, and no   *)
(*     two of its lives have the same; it counts a word as it says it,     *)
(*     never ahead of it (CountInStep), and a JOIN may say one too few,    *)
(*     which the next does not (Lags).                                     *)
(*   A JOIN that says the first number there is comes from a node that     *)
(*     said nothing yet, by any address (FirstOfAll).                      *)
(*   A node that counts apart at each of two addresses says its JOINs by   *)
(*     turns, and one by the address it was not met at last goes on from   *)
(*     the numbers held there (Turns).                                     *)
(*   The session was made no longer ago than a lease while a member that   *)
(*     was there before it is met (young).                                 *)
(*   Of a node that says none, the first number of a new life does not     *)
(*     follow the last one heard (Alike), and a life that stands is not    *)
(*     read as another (Fars).                                             *)
(*   Fewer asks come to nothing one after another than a beat has: one is  *)
(*     lost, or its answer is, or a number missing before it spoils it.    *)
(*   A node answers each ask of one form alike, as long as it lives.       *)
(*   An answer comes in the order it is given in, by whichever address.    *)
(*   Every ask of the first part has an id the asker knows for one of its  *)
(*     last ask: a token in the answer to any of them is a mark, and the   *)
(*     end of each is counted.                                             *)
(*   A node is not heard by one address alone while its JOINs come late.   *)
(*   The loss of a word by one address is found by the next word or by the *)
(*     end of that address, whichever address the member came back by.     *)
(*   An address the member was not met at last ends once a word was heard  *)
(*     there (Strays).                                                     *)
(*   Of a node that says no number of its life, an address that says a     *)
(*     word of another life says a JOIN of it, too, before it ends; and    *)
(*     what the life before said comes within the lease of its lines.      *)
(*   What the lease measures comes after what is on its way: the end of an *)
(*     address after all that was said, the next JOIN before the end of    *)
(*     the lines of a life in doubt.                                       *)
(*                                                                         *)
(* An ask of another node may be of a form that names no key, which a      *)
(* member of the class final answers with its tokens. No such ask bears    *)
(* the id of this asker's last one.                                        *)
(***************************************************************************)
EXTENDS Integers, Sequences

CONSTANTS
    Tokens,         \* the tokens a life may declare, each once
    Hidden,         \* those of them the key of an ask does not cover
    Apart,          \* those on a key no wildcard of it meets, which a datagram of its own asks for
    Classes,        \* what kinds of member there may be
    Beat,           \* the asks of one beat
    Ids,            \* the ids the asker gives its asks, one after another and round again
    TwoPaths,       \* the member stands at two addresses

    Losses,         \* the datagrams that may be lost (bounds the exploration)
    Early,          \* the windows that end while the answer is on its way (bounds it)
    Others,         \* the asks of another node, that name no key (bounds it)
    Cuts,           \* the times the link is cut (bounds it)
    Deaths,         \* the lives that end (bounds it)
    Lates,          \* the JOINs that come behind what was said after them (bounds it)
    Lags,           \* the JOINs that say the count from before the last change (bounds it)
    Fars,           \* the times a life that stands is read as another (bounds it)
    Ghosts,         \* the words of the life before that come behind this one's (bounds it)
    Quiet,          \* the addresses that end with no word of theirs lost (bounds it)
    Strays,         \* the words heard by another address than the last met (bounds it)
    Holes,          \* the numbers missing that no word of a token was under (bounds it)
    Unkeyed,        \* those on a key whose number was not heard (bounds it)
    Behinds,        \* the JOINs a life begins with that may come behind another (bounds it)
    Subscribers,    \* the subscribers of tokens that begin (bounds it)
    SubKeys,        \* each on the key of one token: the first on that of token 1
    Young,          \* the member may have said tokens before the session was there
    Deaf,           \* no subscriber hears tokens till one begins
    Rejoins,        \* a member that was cut off may join again
    Opens,          \* the first JOIN of a life of this design says that it begins one
    FirstOfAll,     \* one that says the first number said nothing by its other address
    Alike,          \* a new life's first number follows the last one heard
    Turns,          \* a member at two addresses counts apart at each, its JOINs by turns
    AtLeaseEnd,     \* the setting token-end-on-link-loss: a cut link tells no token gone

    FrameReturns,   \* a frame of a member in doubt brings it back, as a JOIN does
    AskNamed,       \* a Final counts for the ask whose id it says
    HoleSpoils,     \* an answer a number is missing in is not whole
    WholeKnown,     \* the first part's Final is whole only of a member that answered with tokens
    LateCounts,     \* a whole Final that comes after its window ended counts
    AsksAgain,      \* the second part is asked and answered
    CoveredOnly,    \* a whole answer ends only what its key covers
    PartWhole,      \* the first part of it ends as every ask of that part was answered to its end
    PutAgain,       \* the same life back has its tokens told again at once
    BackAsks,       \* and is asked, unless its copy was right
    PassedAsked,    \* a life that begins past its first number is asked
    FirstTrusted,   \* and one that begins at it is not
    StoodTrusted,   \* one that was there before the session is asked for no token nobody wants
    OnceMet,        \* and is asked behind its first JOIN, whatever answer was on its way
    DoubtAsked,     \* a life doubted that goes on is asked
    RestSettles,    \* till an answer ended, though it was for no token
    HoleUnsures,    \* a hole leaves no line sure
    OwedAsked,      \* the answer owed to a subscriber is asked for where it does not end
    OneAwaited,     \* and as another begins beside it
    HeardAsks,      \* a member that may have ended a token is asked as one begins to hear them
    LateCancels,    \* a number that follows the one held takes back the end of the lines it doubted
    OlderKept,      \* and not of those a JOIN before that one doubted
    FramesProve,    \* the life a JOIN begins is proved by a frame of it, by no other JOIN
    BeginsEnds,     \* a JOIN a life begins with ends the lines of the one held at once
    BeginsUnproved, \* and of each before it, where no frame of the one held was heard
    EndedAsked,     \* and the one held is asked if it goes on
    BeatEnds,       \* a member that gives no whole answer is asked no more
    BacksOff,       \* and one known to is asked past the beat, in no other
    HoleKeepsBeat,  \* a hole does not set the beat back
    LeaseRestarts,  \* the end of the lease a beat began in does
    LifeBeats,      \* and another life has a beat of its own
    LastOutlasts,   \* no cut shorter than the lease swallows a whole beat (GroupAskBeat)
    AddressHoles,   \* an address that ends is a hole of its member's, at once or as it comes back
    ApartTrusted,   \* but not of one that is met as another life, which said nothing there
    NumberKept,     \* the ids of asks go on as a row is given away
    CountAsked,     \* a count of changes past the one held is a hole, of a member that says one
    CountInStep,    \* a member counts a change as it says it, and not before
    CountedEnds,    \* so the silence of one address is none, of a member that says one
    StandingRead,   \* a JOIN says a life and a count of a member that stands too
    AgainCounted,   \* a token said again unasked is counted, as one said first is
    LifeIsSession,  \* a node that joins again after a cut is in the life it was in
    OtherEnds,      \* another life, by the number it says, ends the lines of the one before
    BeforeKept,     \* what the life before said is dropped as it comes late
    EndsWhereMet,   \* the end of a token ends it by the address its node was met at last alone
    SaidWhereMet,   \* and a token said by another may be the life's before
    OursAnywhere,   \* but in the answer that is waited for
    UnreadAsked,    \* a word no line can be made of is a hole, and is not counted
    MarkNamed       \* a token in an answer marks its node if it names the asker's last ask

VARIABLES
    alive, class,   \* the member's life, and what it is
    fresh,          \* the tokens this life has not declared yet
    up,             \* those it declares
    raised,         \* a change is counted that is not made, and whether a JOIN said so
    answer,         \* what is left of the answer it is giving
    link,           \* the group carries datagrams
    chan,           \* what the member said that is on its way
    gap,            \* a datagram behind chan was lost
    missed,         \* how many of those the member counted
    other,          \* one said by its other address was
    asks,           \* the asks on their way to it
    opening,        \* where the JOIN is its life began with: next (ahead of all else), late (what
                    \* was said after it may come first), over (it came and ended the life held), no
    row,            \* what the asker holds of it
    same,           \* the row is of the life the member is in
    behind,         \* how many words the member counted ahead of chan, more than the asker did
    unheard,        \* the asks of the beat that the cut link swallowed
    ever,           \* history: the tokens declared, by whichever life
    heard,          \* history: the tokens of this life the row was told of
    cut,            \* history: a token was told gone that stands, and was heard to
    rash,           \* history: one was, by a cut, ahead of its member's lease
    young,          \* the session began no longer ago than a lease
    deaf,           \* no subscriber hears tokens yet
    wanted,         \* the tokens some subscriber asked the group for
    began,          \* this life said a word that has come, so its JOIN says no first number
    dropped,        \* history: a word was heard of a member no row was of
    lost,           \* history: a cut link took a word
    unowed,         \* history: the tokens a member was met with that nobody is owed word of
    spent           \* what is used up of the bounds

vars == <<alive, class, fresh, up, raised, answer, link, chan, gap, missed, other, asks, row, same,
          opening, behind, unheard, ever, heard, cut, rash, young, deaf, wanted, began, dropped,
          lost, unowed, spent>>

Life == <<alive, class, fresh, up, raised, ever, opening>>
Path == <<link, chan, gap, missed, other, unheard>>
Known == <<row, same, behind, heard, cut, rash>>
Session == <<young, deaf, wanted>>
Past == <<began, dropped, lost, unowed>>
Beside == <<Session, Past>>

NoAnswer == [part |-> "none", id |-> 0, left |-> {}]

NoRow == [at |-> "none", state |-> "right", id |-> 0, lines |-> {}, sure |-> {}, told |-> {},
          asked |-> {},       \* the lines the ask that is out may end
          old |-> {},         \* those told to nobody, as they may have stood before the session
          former |-> {},      \* the lines of a life that may be over
          older |-> {},       \* those of them that were when the life held was doubted last
          proved |-> FALSE,   \* a frame went on from the JOIN the life held is of, or it says its
                              \* number
          short |-> FALSE,    \* the number held is one the member had passed: the next misses some
          answers |-> FALSE,  \* the mark: this life said a token in an answer, or that it is whole
          last |-> FALSE,     \* that answer ended, and may not be whole
          late |-> FALSE,     \* the member is in the life held before that JOIN
          named |-> FALSE,    \* the JOINs of the life say its number and the count of its changes
          recent |-> {},      \* the lines said since the last of them
          talked |-> FALSE,   \* a token was said since, whatever came of it
          kept |-> {},        \* history: the recent ones another life found
          before |-> FALSE,   \* the life held before this one is remembered
          adrift |-> FALSE,   \* its words may be coming: none is read before a JOIN
          doubted |-> FALSE,  \* the life held was doubted, and no whole answer came since
          said |-> FALSE,     \* the member said a token since it was met
          partial |-> FALSE,  \* which tokens stood before it was met is not known
          missing |-> FALSE,  \* a word of a token may have been missed since
          tokens |-> FALSE,   \* the next ask is for the tokens too
          again |-> FALSE,    \* no way: an ask of the beat is left that is made
          apart |-> FALSE,    \* the life is another than the member's words elsewhere are of
          leased |-> FALSE,   \* the lease the last doubt gave the former lines runs
          owed |-> FALSE,     \* the answer to a subscriber's ask did not end yet
          used |-> 0,         \* the asks of the beat: no more for those past it
          since |-> 0]        \* history: those since a whole answer, the lease's end or the life; one
                              \* past the beat is the first of a lease

\* Its JOINs say the number of its life.
Numbered(kind) == kind \in {"named", "full"}

\* How a life of the class begins.
OpeningOf(kind) == IF Opens /\ (kind = "both" \/ Numbered(kind)) THEN "next" ELSE "no"

Init == /\ alive = TRUE
        /\ class \in Classes
        /\ young = Young
        /\ up \in (IF Young THEN SUBSET Tokens ELSE {{}})
        /\ fresh = Tokens \ up
        /\ ever = up
        /\ began = (up # {})
        /\ raised = "no"
        /\ answer = NoAnswer
        /\ link = TRUE
        /\ chan = <<>>
        /\ gap = FALSE
        /\ missed = 0
        /\ other = FALSE
        /\ asks = <<>>
        /\ opening = IF up = {} THEN OpeningOf(class) ELSE "no"
        /\ row = NoRow
        /\ same = FALSE
        /\ behind = 0
        /\ unheard = 0
        /\ heard = {}
        /\ cut = FALSE
        /\ rash = FALSE
        /\ deaf = Deaf
        /\ wanted = {}
        /\ dropped = FALSE
        /\ lost = FALSE
        /\ unowed = {}
        /\ spent = [losses |-> 0, early |-> 0, others |-> 0, cuts |-> 0, deaths |-> 0, lates |-> 0,
                    fars |-> 0, ghosts |-> 0, lags |-> 0, subs |-> 0, quiet |-> 0,
                    strays |-> 0, keys |-> 0, holes |-> 0, here |-> 0, closes |-> 0,
                    overs |-> 0]

Spend(what) == spent' = [spent EXCEPT ![what] = @ + 1]

-----------------------------------------------------------------------------
\* The table of the row: what each event makes of it.

ToAsk(r) == [r EXCEPT !.state = "to ask", !.asked = {}, !.again = FALSE,
                      !.tokens = @ \/ r.missing \/ (r.owed /\ OwedAsked)]

Hole(r) ==
    LET unsure == [r EXCEPT !.sure = IF HoleUnsures \/ r.state \notin {"to ask", "waiting"}
                                     THEN {} ELSE @]
    IN IF r.state = "waiting" /\ ~HoleSpoils THEN unsure
       ELSE ToAsk([unsure EXCEPT !.missing = TRUE, !.used = IF HoleKeepsBeat THEN @ ELSE 0])

\* A number missing that no token was under may have been the answer's that is waited for.
Skip(r) == IF r.state \in {"awaited", "to ask"} \/ (r.state \in {"waiting", "no way"} /\ HoleSpoils)
           THEN ToAsk(r) ELSE r

Back(r) ==
    LET stands == [r EXCEPT !.at = "in",
                            !.told = IF PutAgain THEN @ \cup (r.lines \ r.old) ELSE @]
    IN IF (BackAsks /\ r.state # "right") \/ (r.state = "no way" /\ r.answers)
       THEN ToAsk([stands EXCEPT !.missing = TRUE]) ELSE stands

\* A life that is held from here on. What it said ahead of its JOIN no row heard.
Begins(r, first) == IF PassedAsked /\ ~(first /\ FirstTrusted) THEN Hole(r) ELSE r

\* A node no row was of. In the first lease of the session it may have been there before, and what
\* stood then is owed to nobody but a subscriber that asked for it. The session's own first ask, or
\* a subscriber's, may be answered already, and what of that came ahead of the JOIN was dropped.
Meets(r, named, first) ==
    LET held == [NoRow EXCEPT !.id = r.id, !.at = "in", !.named = named, !.answers = named,
                              !.proved = named]
        part == [held EXCEPT !.partial = TRUE]
    IN IF ~young \/ first THEN Begins(held, first)
       ELSE IF wanted # {} /\ ~OnceMet
            THEN [part EXCEPT !.state = "awaited", !.used = 1, !.owed = TRUE]
       ELSE ToAsk([part EXCEPT !.tokens = (wanted # {}) \/ ~StoodTrusted])

\* A life the asker cannot tell is the one it knows. The life held stays the one before a JOIN that
\* no frame followed.
Unknown(r, named, first) ==
    Begins([r EXCEPT !.at = "in", !.state = "right", !.sure = {}, !.asked = {},
                     !.former = r.lines,
                     !.older = IF r.proved \/ named THEN r.former ELSE @,
                     !.proved = named, !.named = named, !.answers = named, !.short = FALSE,
                     !.last = FALSE, !.late = FALSE, !.doubted = TRUE,
                     !.recent = {}, !.talked = FALSE, !.kept = {}, !.before = FALSE,
                     !.adrift = FALSE,
                     !.partial = FALSE, !.missing = FALSE, !.tokens = FALSE, !.owed = FALSE,
                     !.again = FALSE, !.apart = TRUE,
                     !.leased = r.lines # {} \/ (TwoPaths /\ Strays + Ghosts > 0),
                     !.used = IF LifeBeats THEN 0 ELSE @,
                     !.since = IF LifeBeats THEN 0 ELSE @], first)

\* A JOIN a life begins with: the one held is over, and with it all it said. It is doubted all the
\* same: the JOIN may have come late, behind a word of the life it began.
Ended(r, named) ==
    IF ~BeginsEnds THEN Unknown(r, named, TRUE)
    ELSE [Unknown([r EXCEPT !.lines = {}, !.told = {}, !.old = {}, !.former = {}, !.older = {},
                            !.said = FALSE], named, TRUE) EXCEPT !.doubted = EndedAsked]

\* The number of a frame, or of a JOIN, that follows the one held, with some missing before it or
\* none. A JOIN may be one more that came late, so it proves nothing of the life it goes on.
Follows(r, missing, frame) ==
    LET former == IF ~LateCancels THEN r.former ELSE IF OlderKept THEN r.older ELSE {}
        known == [r EXCEPT !.proved = TRUE, !.late = FALSE, !.apart = FALSE,
                           !.former = former, !.older = former]
        goes == IF r.late
                THEN IF known.state = "right" /\ known.doubted /\ DoubtAsked
                     THEN ToAsk([known EXCEPT !.missing = TRUE]) ELSE known
                ELSE [r EXCEPT !.proved = @ \/ frame \/ ~FramesProve]
        level == [goes EXCEPT !.short = FALSE]
        stands == IF level.at = "doubt" THEN Back(level) ELSE level
    IN IF missing \/ r.short THEN Hole(stands) ELSE stands

\* asked is whether it is a word of an answer. One that may have stood before the session is told to
\* a subscriber that wants those that stand.
Says(r, i, asked) ==
    LET stood == asked /\ r.partial /\ ~r.missing /\ wanted = {} /\ i \notin r.told
    IN [r EXCEPT !.lines = @ \cup {i}, !.sure = @ \cup {i}, !.asked = @ \ {i},
                 !.told = IF stood THEN @ ELSE @ \cup {i},
                 !.old = IF stood THEN @ \cup {i} ELSE @ \ {i},
                 !.former = @ \ {i}, !.older = @ \ {i}, !.said = TRUE,
                 !.talked = @ \/ r.named,
                 !.recent = IF r.named THEN @ \cup {i} ELSE @]

\* A token this life may not have said: it was heard by another address than the member was met at
\* last. It ends as the lines of the life before do, or as that address does and an ask is made.
OfBefore(r, i, asked) ==
    LET stood == asked /\ r.partial /\ ~r.missing /\ wanted = {} /\ i \notin r.told
    IN [r EXCEPT !.said = TRUE,
                 !.told = IF stood THEN @ ELSE @ \cup {i},
                 !.old = IF ~stood THEN @ \ {i} ELSE IF i \in r.lines THEN @ ELSE @ \cup {i},
                 !.former = IF i \in r.lines THEN @ ELSE @ \cup {i},
                 !.lines = @ \cup {i}]

\* A Final with no token is what a member says that ended its tokens and what one says that never
\* says them to an ask. The first is known by a token in an answer.
SaysIn(r, i, id) ==
    Says([r EXCEPT !.answers = @ \/ (id # 0 /\ id = r.id) \/ ~MarkNamed], i, TRUE)

Less(r, gone) == [r EXCEPT !.lines = @ \ gone, !.sure = @ \ gone, !.told = @ \ gone,
                           !.asked = @ \ gone, !.old = @ \ gone, !.former = @ \ gone,
                           !.older = @ \ gone]

Ends(r, i) == [Less(r, {i}) EXCEPT !.recent = @ \ {i}]

Counts(r, id) == /\ r.state = "waiting" \/ (LateCounts /\ r.state = "no way")
                 /\ id = r.id \/ ~AskNamed

Whole(r) == [Less(r, r.asked) EXCEPT
                 !.state = "right", !.used = 0, !.since = 0, !.last = FALSE, !.answers = TRUE,
                 !.again = FALSE,
                 !.kept = @ \ r.asked, !.recent = @ \ r.asked, !.asked = {},
                 !.doubted = FALSE, !.partial = FALSE, !.missing = FALSE, !.tokens = FALSE,
                 !.owed = FALSE]

\* The end of an answer to the ask of a subscriber, whose id is none of the asker's own.
OwedEnds(r) == IF r.state = "awaited" THEN [r EXCEPT !.state = "right", !.used = 0, !.owed = FALSE]
               ELSE [r EXCEPT !.owed = FALSE]

FinalOfFirst(r, id) ==
    IF id > Ids THEN OwedEnds(r)
    ELSE IF ~Counts(r, id) THEN r
    ELSE IF r.answers \/ ~WholeKnown
         THEN Whole(r)
    ELSE IF r.state = "waiting" THEN [r EXCEPT !.last = TRUE] ELSE [r EXCEPT !.again = FALSE]

FinalOfSecond(r, id) == IF Counts(r, id) THEN Whole(r) ELSE r

\* The end of the answer to an ask for no token: it says nothing of them. Nobody heard any as the ask
\* of a life that was doubted went out, and missing stays for the one who will.
FinalOfRest(r, id) ==
    IF ~Counts(r, id) THEN r
    ELSE [r EXCEPT !.state = IF r.owed THEN "awaited" ELSE "right", !.since = 0, !.last = FALSE,
                   !.used = IF r.owed THEN 1 ELSE 0, !.asked = {}, !.partial = TRUE,
                   !.again = FALSE, !.doubted = @ /\ ~RestSettles]

\* The window of the ask is over. What comes of its answer is read till the next one is made.
Over(r) == IF r.state = "awaited" THEN ToAsk([r EXCEPT !.last = FALSE])
           ELSE [r EXCEPT !.last = FALSE, !.state = "no way",
                          !.again = IF r.used < Beat THEN ~BeatEnds \/ ~r.last \/ r.answers
                                    ELSE BacksOff /\ r.answers,
                          !.tokens = @ \/ r.missing \/ (r.owed /\ OwedAsked)]

\* A JOIN says the number of another life than the one held: that one is over. What was said since
\* its last JOIN may be of either, and an ask that covers it will tell.
Other(r, first) ==
    LET unsure == (r.recent \cap r.told) \ Hidden
        stays == IF OtherEnds THEN unsure ELSE r.lines
        begun == [r EXCEPT !.at = "in", !.state = "right", !.lines = stays, !.told = @ \cap stays,
                           !.sure = {}, !.asked = {}, !.old = {}, !.former = {}, !.older = {},
                           !.proved = TRUE, !.short = FALSE, !.answers = TRUE,
                           !.last = FALSE, !.late = FALSE, !.doubted = FALSE,
                           !.again = FALSE, !.apart = FALSE,
                           !.partial = FALSE, !.missing = FALSE, !.tokens = FALSE,
                           !.owed = FALSE,
                           !.recent = {}, !.talked = FALSE, !.kept = unsure, !.before = TRUE,
                           !.adrift = FALSE, !.used = 0, !.since = 0]
    IN Begins(IF r.talked THEN ToAsk([begun EXCEPT !.missing = TRUE]) ELSE begun, first)

\* A subscriber begins that wants no token told that stood before. A member that may have ended one
\* it said is asked.
Listens(r) ==
    IF /\ HeardAsks /\ r.at # "none" /\ r.said /\ r.missing
       /\ r.state \in {"waiting", "no way"} \/ (r.state = "right" /\ r.partial)
    THEN ToAsk(r) ELSE r

\* One begins that wants those that stand: it asks the group for them, and is told of those held. An
\* ask past the beat may be leases off, and it waits for none.
Wants(r) ==
    LET shown == [r EXCEPT !.told = IF r.at = "in" THEN @ \cup r.lines ELSE @, !.old = {}]
        awaits == [shown EXCEPT !.state = "awaited", !.used = 1, !.since = 0, !.owed = TRUE,
                                !.asked = {}]
    IN CASE r.state = "right" ->
              IF ~r.partial THEN shown
              ELSE IF r.said /\ r.missing THEN Listens(shown) ELSE awaits
         [] r.state \in {"waiting", "no way"} /\ r.said /\ r.missing -> ToAsk(shown)
         [] OTHER -> IF r.owed THEN (IF OneAwaited THEN ToAsk(shown) ELSE shown)
                     ELSE IF r.state = "no way" /\ (~r.again \/ (BacksOff /\ r.used >= Beat))
                     THEN awaits
                     ELSE [shown EXCEPT !.owed = TRUE]

Takes(r) == /\ row' = r
            /\ UNCHANGED rash
            /\ cut' = (cut \/ (row.told \ r.told) \cap up \cap heard # {})

-----------------------------------------------------------------------------
\* The member.

Tells(kind) == kind \in {"token", "end", "again"}

\* The words the member counts, in the number its next JOIN says. One a JOIN has counted ahead is
\* not counted again.
Counted(kind, ahead) ==
    IF Numbered(class) /\ (\/ kind = "end"
                           \/ kind = "token" /\ ~ahead
                           \/ kind = "again" /\ AgainCounted)
    THEN 1 ELSE 0

\* What it says comes behind what is on its way, or is lost, by the address the asker counts or, of
\* a word that is no answer, by the other.
Say(kind, what, id) ==
    LET counted == Counted(kind, raised = "said")
    IN /\ raised' = IF kind = "token" THEN "no" ELSE raised
       /\ \/ /\ link
             /\ chan' = Append(chan, [kind |-> kind, what |-> what, id |-> id, hole |-> gap,
                                      change |-> missed])
             /\ gap' = FALSE
             /\ missed' = 0
             /\ UNCHANGED <<other, began, lost, spent>>
          \/ /\ ~link
             /\ gap' = TRUE
             /\ missed' = missed + counted
             /\ lost' = TRUE
             /\ UNCHANGED <<chan, other, began, spent>>
          \/ /\ link /\ spent.losses < Losses
             /\ Spend("losses")
             /\ \/ gap' = TRUE /\ missed' = missed + counted /\ UNCHANGED <<other, began>>
                \/ /\ TwoPaths /\ Tells(kind)
                   /\ Numbered(class) \/ row.at = "none" \/ (same /\ ~row.apart)
                   /\ other' = TRUE
                   /\ missed' = missed + counted
                   /\ began' = (began \/ FirstOfAll)
                   /\ UNCHANGED gap
             /\ UNCHANGED <<chan, lost>>

CountAhead ==
    /\ ~CountInStep /\ alive /\ Numbered(class) /\ raised = "no" /\ fresh # {}
    /\ raised' = "raised"
    /\ UNCHANGED <<alive, class, fresh, up, ever, opening, answer, Path, asks, Known, Beside,
                   spent>>

Declare(i) ==
    /\ alive /\ i \in fresh
    /\ CountInStep \/ ~Numbered(class) \/ raised # "no"
    /\ fresh' = fresh \ {i}
    /\ up' = up \cup {i}
    /\ ever' = ever \cup {i}
    /\ Say("token", i, 0)
    /\ UNCHANGED <<alive, class, opening, answer, link, asks, unheard, Known, Session, dropped,
                   unowed>>

\* An answer with no end of its own that is heard as one is over as its tokens are said.
OrOver(a) == IF a.part \in {"again", "apart"} /\ a.left = {} THEN NoAnswer ELSE a

\* What is left to say, without the token i.
Without(i) == OrOver([answer EXCEPT !.left = @ \ {i}])

End(i) ==
    /\ alive /\ i \in up
    /\ up' = up \ {i}
    /\ answer' = Without(i)
    /\ Say("end", i, 0)
    /\ UNCHANGED <<alive, class, fresh, ever, opening, link, asks, unheard, Known, Session,
                   dropped, unowed>>

\* The key of an ask: of one that names none and of the asker's own, every token but the hidden; of
\* a subscriber's, its own.
Covers(id) == IF SubKeys /\ id > Ids THEN {id - Ids} ELSE Tokens

\* An ask whose first part two datagrams carry may come as one of them alone: without the keys apart,
\* or for those and no others.
WithoutApart(id) == Ids + Subscribers + id
ApartAlone(id) == Ids + WithoutApart(id)
PartOf(asked) == IF asked < WithoutApart(1) THEN "first"
                 ELSE IF asked < ApartAlone(1) THEN "some" ELSE "apart"
AskOf(asked) == IF PartOf(asked) = "first" THEN asked ELSE ((asked - WithoutApart(1)) % Ids) + 1

\* An ask for no token has its id below none.
Hear ==
    /\ alive /\ answer = NoAnswer /\ asks # <<>>
    /\ asks' = Tail(asks)
    /\ LET asked == Head(asks)
           part == PartOf(asked)
           id == AskOf(asked)
           covered == (up \ Hidden) \cap Covers(id)
       IN answer' = IF class \in {"mute", "full"} THEN NoAnswer
                    ELSE IF asked < 0 THEN [part |-> "rest", id |-> -asked, left |-> {}]
                    ELSE OrOver([part |-> part, id |-> id,
                                 left |-> IF class = "final" /\ id # 0 THEN {}
                                          ELSE IF part = "some" THEN covered \ Apart
                                          ELSE IF part = "apart" THEN covered \cap Apart
                                          ELSE covered])
    /\ UNCHANGED <<Life, Path, Known, Beside, spent>>

Answer ==
    /\ \/ \E i \in answer.left :
            /\ answer' = Without(i)
            /\ Say(IF answer.part = "again" THEN "again" ELSE "answer", i, answer.id)
       \/ /\ answer.part = "rest"
          /\ answer' = NoAnswer
          /\ Say("final of rest", 0, answer.id)
       \/ /\ answer.part = "first" /\ answer.left = {}
          /\ answer' = IF class = "both" /\ AsksAgain THEN [answer EXCEPT !.part = "second"]
                       ELSE NoAnswer
          /\ Say("final of first", 0, answer.id)
       \/ \* The second part says every token again, on whatever key: here, what the first left out.
          /\ answer.part = "some" /\ answer.left = {}
          /\ answer' = IF class \in {"both", "named"} /\ AsksAgain
                       THEN [answer EXCEPT !.part = "second", !.left = up \cap Apart]
                       ELSE NoAnswer
          /\ Say("final of some", 0, answer.id)
       \/ /\ answer.part = "second" /\ answer.left = {}
          /\ answer' = NoAnswer
          /\ Say("final of second", 0, answer.id)
    /\ UNCHANGED <<alive, class, fresh, up, ever, opening, link, asks, unheard, Known, Session,
                   dropped, unowed>>

Die ==
    /\ alive /\ spent.deaths < Deaths
    /\ Spend("deaths")
    /\ alive' = FALSE
    /\ up' = {}
    /\ answer' = NoAnswer
    /\ asks' = <<>>
    /\ other' = FALSE
    /\ UNCHANGED <<class, fresh, raised, ever, opening, link, chan, gap, missed, unheard, Known,
                   Beside>>

\* A node of its group went, and its table has a row for the asker: it answers from here on.
GetsRoom ==
    /\ alive /\ class = "full"
    /\ class' = "named"
    /\ UNCHANGED <<alive, fresh, up, raised, ever, opening, answer, Path, asks, Known, Beside, spent>>

\* It starts anew: another session, and another life.
Restart ==
    /\ ~alive /\ chan = <<>> /\ opening \notin {"next", "late"}
    /\ alive' = TRUE
    /\ class' \in Classes
    /\ opening' = OpeningOf(class')
    /\ fresh' = Tokens
    /\ link' = TRUE
    /\ gap' = FALSE
    /\ missed' = 0
    /\ raised' = "no"
    /\ same' = FALSE
    /\ behind' = 0
    /\ unheard' = 0
    /\ heard' = {}
    /\ began' = FALSE
    /\ unowed' = {}
    /\ UNCHANGED <<up, ever, answer, chan, other, asks, row, cut, rash, Session, dropped, lost,
                   spent>>

-----------------------------------------------------------------------------
\* The group.

RECURSIVE CountedIn(_)
CountedIn(words) == IF words = <<>> THEN 0
                    ELSE Head(words).change + Counted(Head(words).kind, FALSE)
                             + CountedIn(Tail(words))

Cut ==
    /\ alive /\ link /\ spent.cuts < Cuts
    /\ Spend("cuts")
    /\ link' = FALSE
    /\ gap' = (gap \/ chan # <<>>)
    /\ missed' = missed + CountedIn(chan)
    /\ lost' = (lost \/ chan # <<>>)
    /\ chan' = <<>>
    /\ asks' = <<>>
    /\ opening' = IF opening = "over" THEN "over" ELSE "no"
    /\ unheard' = IF row.state = "waiting" THEN 1 ELSE 0
    /\ UNCHANGED <<alive, class, fresh, up, raised, ever, answer, other, Known, Session, began,
                   dropped, unowed>>

\* A cut that swallowed a whole beat was longer than the lease: the member is in doubt first.
Healed == /\ ~link
          /\ ~LastOutlasts \/ row.at # "in" \/ unheard < Beat
          /\ link' = TRUE
          /\ unheard' = 0

\* The link is back before the member noticed.
Heal ==
    /\ Healed
    /\ UNCHANGED <<Life, answer, chan, gap, missed, other, asks, Known, Beside, spent>>

\* The member noticed: it joins again, and says each token it holds. Its numbers and its count go
\* on, as the life does.
Rejoin ==
    /\ Rejoins /\ alive /\ Healed
    /\ answer' = IF up = {} THEN NoAnswer ELSE [part |-> "again", id |-> 0, left |-> up]
    /\ IF LifeIsSession THEN UNCHANGED <<gap, missed, same, behind, began>>
       ELSE gap' = FALSE /\ missed' = 0 /\ same' = FALSE /\ behind' = 0 /\ began' = FALSE
    /\ UNCHANGED <<Life, chan, other, asks, row, heard, cut, rash, Session, dropped, lost, unowed,
                   spent>>

OtherAsks ==
    /\ alive /\ link /\ spent.others < Others
    /\ Spend("others")
    /\ asks' = Append(asks, 0)
    /\ UNCHANGED <<Life, answer, Path, Known, Beside>>

-----------------------------------------------------------------------------
\* The asker.

Front == Head(chan)

Made(r) == CASE Front.kind \in {"token", "again"} -> Says(r, Front.what, FALSE)
             [] Front.kind = "answer" -> SaysIn(r, Front.what, Front.id)
             [] Front.kind = "end" -> Ends(r, Front.what)
             [] Front.kind = "final of rest" -> FinalOfRest(r, Front.id)
             [] Front.kind = "final of first" -> FinalOfFirst(r, Front.id)
             [] Front.kind = "final of some" -> IF PartWhole THEN r ELSE FinalOfFirst(r, Front.id)
             [] OTHER -> FinalOfSecond(r, Front.id)

\* The word is one no line can be made of: the number of its key was not heard.
CanBeUnread == Front.kind \in {"token", "again"} /\ spent.keys < Unkeyed

Unread(r) == IF UnreadAsked THEN Hole(r) ELSE r

\* The word is in the answer that is waited for. No life before has that ask.
Answers(r) == /\ OursAnywhere /\ Front.kind = "answer" /\ Front.id = r.id
              /\ r.state \in {"waiting", "no way"}

\* What a word makes of the row that was heard by another address than the member was met at last.
MadeElsewhere(r) ==
    IF Front.kind = "end" THEN IF EndsWhereMet THEN Hole(r) ELSE Made(r)
    ELSE IF ~SaidWhereMet \/ Answers(r) THEN Made(r)
    ELSE IF r.named THEN ToAsk([r EXCEPT !.missing = TRUE])
    ELSE OfBefore(r, Front.what, Front.kind = "answer")

\* The next JOIN of a member that counts its words says what was missed by whichever address.
Counting == row.named /\ CountedEnds

\* Another that stood at two addresses comes back with a number missing, whatever was heard: what it
\* said by the other in the silence is not known.
Missing(hole) == hole \/ (AddressHoles /\ TwoPaths /\ row.at = "doubt")

HeardNow == IF Front.kind \in {"token", "answer", "again"} THEN heard \cup {Front.what} ELSE heard

\* A word of a member whose JOINs count its words. A number missing before it is no hole yet: the
\* next JOIN says whether a word of a token was in it. But an answer may be missing what was.
\* Counted by neither where the copy has the token (AgainCounted), a token said again would be
\* counted by the asker alone where it has it not.
ReadCounted ==
    IF BeforeKept /\ row.before /\ (Front.hole \/ row.adrift)
    THEN /\ row' = [row EXCEPT !.adrift = TRUE]
         /\ behind' = behind + Front.change + Counted(Front.kind, FALSE)
         /\ UNCHANGED <<other, same, heard, cut, rash, dropped, spent>>
    ELSE LET stands == IF row.at = "doubt" THEN Back(row) ELSE row
             held == IF Missing(FALSE) THEN Hole(stands)
                     ELSE IF Front.hole THEN Skip(stands) ELSE stands
             alone == ~AgainCounted /\ Front.kind = "again" /\ Front.what \notin row.lines
         IN /\ \/ /\ Takes(Made(held))
                  /\ behind' = behind + Front.change - (IF alone THEN 1 ELSE 0)
                  /\ heard' = HeardNow
                  /\ UNCHANGED spent
               \/ /\ CanBeUnread
                  /\ Spend("keys")
                  /\ Takes(Unread(held))
                  /\ behind' = behind + Front.change
                                + (IF UnreadAsked THEN Counted(Front.kind, FALSE) ELSE 0)
                  /\ UNCHANGED heard
            /\ UNCHANGED <<same, other, dropped>>

ReadPlain ==
    /\ IF row.at = "none" \/ (~same /\ ~Alike)
       THEN \* its number is near none that is held
            dropped' = TRUE /\ UNCHANGED <<Known, other, spent>>
       ELSE IF row.at = "doubt" /\ ~FrameReturns
       THEN same' = TRUE /\ UNCHANGED <<row, other, behind, heard, cut, rash, dropped, spent>>
       ELSE /\ LET held == Follows(row, Missing(Front.hole), TRUE)
               IN \/ Takes(Made(held)) /\ heard' = HeardNow /\ UNCHANGED spent
                  \/ /\ CanBeUnread
                     /\ Spend("keys")
                     /\ Takes(Unread(held))
                     /\ UNCHANGED heard
            /\ same' = TRUE
            /\ UNCHANGED <<other, behind, dropped>>

Read ==
    /\ chan # <<>> /\ opening # "next"
    /\ chan' = Tail(chan)
    /\ began' = TRUE
    /\ IF row.named /\ (same \/ Alike) THEN ReadCounted ELSE ReadPlain
    /\ UNCHANGED <<Life, answer, link, gap, missed, asks, unheard, Session, lost, unowed>>

\* The same by another address than the member was met at last: its numbers say nothing of the life.
\* A word that is not read is counted by the member alone. Whose a token was of a member that gives
\* none to an ask is never known, so nobody is owed word of it.
ReadElsewhere ==
    /\ TwoPaths /\ chan # <<>> /\ opening # "next"
    /\ row.at = "in" /\ same /\ (row.named \/ ~row.apart)
    /\ Tells(Front.kind) \/ Front.kind = "answer"
    /\ ~Front.hole /\ ~row.adrift
    /\ spent.strays < Strays
    /\ Spend("strays")
    /\ chan' = Tail(chan)
    /\ began' = TRUE
    /\ other' = TRUE
    /\ Takes(MadeElsewhere(row))
    /\ heard' = IF ~SaidWhereMet \/ Answers(row) THEN HeardNow ELSE heard
    /\ behind' = IF row.named THEN behind + Front.change + Counted(Front.kind, FALSE) ELSE behind
    /\ unowed' = IF class \in {"final", "mute"} /\ Front.kind # "end"
                 THEN unowed \cup {Front.what} ELSE unowed
    /\ UNCHANGED <<Life, answer, link, gap, missed, asks, unheard, same, Session, dropped, lost>>

\* The JOIN that is read says the first number there is: the member said nothing ahead of it.
First == ~began /\ ~(gap /\ chan = <<>>)

\* The tokens that stood before the member was met: those it declares or ended that are not on their
\* way.
Unowed(r) == IF r.partial
             THEN Tokens \ (fresh \cup heard \cup {chan[i].what : i \in {j \in DOMAIN chan :
                                                                          chan[j].kind = "token"}})
             ELSE {}

Met(r) == Takes(r) /\ unowed' = Unowed(r)

\* What a JOIN that says no number of its life makes of a row that has none either.
JoinPlain ==
    /\ ~Numbered(class) /\ ~row.named
    /\ behind' = 0
    /\ UNCHANGED <<raised, other>>
    /\ \/ /\ same \/ (Alike /\ row.at # "none")
          /\ Takes(Follows(row, Missing(gap /\ chan = <<>>), FALSE))
          /\ UNCHANGED <<unowed, spent>>
       \/ /\ ~same /\ (~Alike \/ row.at = "none")
          /\ IF row.at = "none" THEN Met(Meets(row, FALSE, First))
             ELSE Takes(Unknown(row, FALSE, First)) /\ UNCHANGED unowed
          /\ UNCHANGED spent
       \/ /\ same /\ spent.fars < Fars
          /\ Spend("fars")
          /\ Takes(Unknown(row, FALSE, First))
          /\ UNCHANGED unowed

\* The words the member counted by the JOIN that is read, less those the asker did.
Ahead == behind + (IF chan = <<>> THEN missed ELSE 0)

\* What one that says it makes of a row that has one. The count is that of the words of tokens said
\* before the JOIN, and another than the count held is a hole, whatever else was lost. One that says
\* too few is a hole at the next.
JoinCounted ==
    /\ Numbered(class) /\ row.named
    /\ IF row.at = "in" /\ ~StandingRead
       THEN Takes(row) /\ behind' = Ahead /\ UNCHANGED <<raised, other, unowed, spent>>
       ELSE IF same
       THEN \E lags \in BOOLEAN :
            LET stands == IF row.at = "doubt" THEN Back(row) ELSE row
                says == Ahead + (IF raised = "raised" THEN 1 ELSE 0) - (IF lags THEN 1 ELSE 0)
                lack == (gap /\ chan = <<>>) \/ row.adrift
                held == IF (CountAsked /\ says # 0) \/ Missing(FALSE) THEN Hole(stands)
                        ELSE IF lack THEN Skip(stands) ELSE stands
            IN /\ lags => Ahead > 0 /\ spent.lags < Lags
               /\ IF lags THEN Spend("lags") ELSE UNCHANGED spent
               /\ behind' = IF lags THEN 1 ELSE 0
               /\ Takes([held EXCEPT !.adrift = FALSE, !.recent = {}, !.talked = FALSE])
               /\ raised' = IF raised = "raised" /\ ~lags THEN "said" ELSE raised
               /\ UNCHANGED <<other, unowed>>
       ELSE /\ Takes(Other(row, First))
            /\ behind' = 0
            /\ UNCHANGED <<raised, other, unowed, spent>>

\* A node says the number of its life in every JOIN of it or in none, so where only the row or only
\* the JOIN has one it is another life; which lines are its is not known.
JoinOther ==
    /\ Numbered(class) # row.named
    /\ behind' = 0
    /\ IF row.at = "none" THEN Met(Meets(row, Numbered(class), First))
       ELSE Takes(Unknown(row, Numbered(class), First)) /\ UNCHANGED unowed
    /\ UNCHANGED <<raised, other, spent>>

\* A JOIN may come between any two datagrams. One behind the last says what is missing at the end.
ReadJoin ==
    /\ alive /\ link /\ opening # "next"
    /\ began' = ~First
    /\ gap' = (gap /\ chan # <<>>)
    /\ missed' = IF chan = <<>> THEN 0 ELSE missed
    /\ same' = TRUE
    /\ JoinPlain \/ JoinCounted \/ JoinOther
    /\ UNCHANGED <<alive, class, fresh, up, ever, opening, answer, link, chan, asks, unheard,
                   heard, Session, dropped, lost>>

\* A JOIN the member said before much else comes behind it, and is read as another life's where it
\* says no number of its own. A second may have been said between the first and what came ahead of
\* both: by the number of the first it goes on. One of a node no row is of is the first it is met
\* by.
LateJoin ==
    /\ alive /\ spent.lates < Lates
    /\ Spend("lates")
    /\ \/ /\ same /\ ~row.named /\ row.at = "in"
          /\ LET late == row.proved \/ row.late
             IN \E first \in BOOLEAN :
                    Takes([Unknown(row, FALSE, first) EXCEPT !.late = late, !.short = ~late])
          /\ UNCHANGED <<same, unowed>>
       \/ /\ same /\ ~row.named /\ row.at = "in" /\ row.late
          /\ LET held == IF FramesProve THEN row
                         ELSE [row EXCEPT !.proved = TRUE, !.late = FALSE, !.short = TRUE]
             IN Takes(held) \/ Takes(Hole(held))
          /\ UNCHANGED <<same, unowed>>
       \/ /\ row.at = "none" /\ ~Numbered(class) /\ began /\ opening # "next"
          /\ \E first \in BOOLEAN : Met([Meets(row, FALSE, first) EXCEPT !.short = TRUE])
          /\ same' = TRUE
    /\ UNCHANGED <<Life, answer, Path, asks, behind, heard, Session, began, dropped, lost>>

\* The JOIN the life held is of says the first number of the life, too, or, by chance, its last word
\* said the one before it (Alike). A life states no number as it begins that was heard of it, so the
\* second tells another life.
StatesNext == /\ ~Numbered(class) /\ ~row.named /\ ~began
              /\ same \/ (Alike /\ row.at # "none")

\* The JOIN the life began with is heard. overs counts, as history, those that ended the life they
\* began: what it said after came ahead of them.
ReadOpening ==
    /\ opening \in {"next", "late"}
    /\ opening = "late" => ~row.named
    /\ behind' = 0
    /\ same' = TRUE
    /\ IF row.at # "none" /\ ~(Numbered(class) /\ row.named)
          /\ ~(StatesNext /\ ~(BeginsEnds /\ (row.proved \/ BeginsUnproved)))
       THEN LET late == same /\ (row.proved \/ row.late)
            IN /\ row' = [Ended(row, Numbered(class)) EXCEPT !.late = late,
                                                            !.short = began /\ ~late]
               /\ opening' = "over"
               /\ IF same THEN Spend("overs") ELSE UNCHANGED spent
               /\ UNCHANGED <<cut, rash, unowed>>
       ELSE /\ opening' = "no"
            /\ IF row.at = "none"
               THEN Met([Meets(row, Numbered(class), TRUE) EXCEPT !.short = began])
               ELSE /\ Takes(IF row.named THEN Other(row, TRUE)
                             ELSE Follows(row, Missing(FALSE), FALSE))
                    /\ UNCHANGED unowed
            /\ UNCHANGED spent
    /\ UNCHANGED <<alive, class, fresh, up, raised, ever, answer, Path, asks, heard, Session, began,
                   dropped, lost>>

LoseOpening ==
    /\ opening \in {"next", "late"} /\ spent.losses < Losses
    /\ Spend("losses")
    /\ opening' = "no"
    /\ UNCHANGED <<alive, class, fresh, up, raised, ever, answer, Path, asks, Known, Beside>>

\* What was said after it may come ahead of it.
OpeningLags ==
    /\ alive /\ link /\ ~Numbered(class) /\ opening = "next" /\ spent.closes < Behinds
    /\ Spend("closes")
    /\ opening' = "late"
    /\ UNCHANGED <<alive, class, fresh, up, raised, ever, answer, Path, asks, Known, Beside>>

\* What the life before said comes behind the first JOIN of this one: a JOIN, or the end of a token.
\* The asker holds the numbers of both. No number says of a word that is not the next of this life
\* which of the two it is of, so it waits for a JOIN.
BehindItsLife ==
    /\ alive /\ same /\ row.named /\ row.before /\ spent.ghosts < Ghosts
    /\ Spend("ghosts")
    /\ \/ IF BeforeKept THEN UNCHANGED <<row, same, cut, rash>>
          ELSE Takes(Other(row, FALSE)) /\ same' = FALSE
       \/ /\ \E i \in Tokens :
                IF BeforeKept THEN row' = [row EXCEPT !.adrift = TRUE] /\ UNCHANGED <<cut, rash>>
                ELSE Takes(Ends(Skip(row), i))
          /\ UNCHANGED same
    /\ UNCHANGED <<Life, answer, Path, asks, behind, heard, Beside>>

\* The life before the one that is held may have words on their way, by an address this one was not
\* met at last.
MaySayMore == /\ TwoPaths /\ alive /\ same /\ row.at = "in"
              /\ row.before \/ (row.apart /\ row.leased)

\* A token the life before said comes late. The asker cannot tell it from one of this life.
SaidElsewhere ==
    /\ MaySayMore
    /\ spent.deaths > 0 /\ spent.ghosts < Ghosts
    /\ Spend("ghosts")
    /\ \E i \in ever, asked \in BOOLEAN :
          Takes(IF ~SaidWhereMet THEN Says(row, i, FALSE)
                ELSE IF row.named THEN ToAsk([row EXCEPT !.missing = TRUE])
                ELSE OfBefore(row, i, asked))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, Beside>>

\* So does the end of one, and it asks.
EndElsewhere ==
    /\ MaySayMore
    /\ spent.deaths > 0 /\ spent.ghosts < Ghosts
    /\ Spend("ghosts")
    /\ \E i \in ever : Takes(IF EndsWhereMet THEN Hole(row) ELSE Ends(row, i))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, Beside>>

\* A JOIN by the address the member was not met at last, of one that counts apart at each. It goes on
\* from the numbers held there, so the life they are of is the member's, as behind a JOIN that came
\* late.
JoinAside ==
    /\ Turns /\ TwoPaths /\ alive /\ link /\ same /\ opening # "next"
    /\ ~Numbered(class) /\ ~row.named /\ row.at # "none"
    /\ Takes(Follows([row EXCEPT !.late = TRUE], Missing(FALSE), FALSE))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, Beside, spent>>

\* The lease of one address of the member runs out while another stands. Of a member in doubt none
\* does: all of them have. It came back by one, and what it said by another since is still to be
\* found.
\* here is whether the member was met there last.
AddressEnd ==
    /\ row.at # "doubt" /\ chan = <<>>
    /\ LET silent(here) ==
               IF row.at # "in" THEN row
               ELSE IF Counting THEN Skip(row)
               ELSE IF row.apart /\ ~here /\ ~row.named /\ ApartTrusted THEN row
               ELSE IF AddressHoles THEN Hole(row) ELSE row
       IN \/ other /\ other' = FALSE /\ Takes(silent(FALSE)) /\ UNCHANGED spent
          \/ /\ ~other /\ TwoPaths /\ alive /\ row.at = "in" /\ spent.quiet < Quiet
             /\ \E here \in BOOLEAN :
                   /\ spent' = [spent EXCEPT !.quiet = @ + 1, !.here = @ + (IF here THEN 1 ELSE 0)]
                   /\ Takes(silent(here))
             /\ UNCHANGED other
    /\ UNCHANGED <<Life, answer, link, chan, gap, missed, asks, unheard, same, behind, heard,
                   Beside>>

\* A number is missing of another channel than the one the words of tokens go by.
HoleBeside ==
    /\ alive /\ same /\ row.at = "in" /\ spent.holes < Holes
    /\ Spend("holes")
    /\ Takes(IF row.named THEN Skip(row) ELSE Hole(row))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, Beside>>

\* The session is a lease old: each node that was there before it was heard, or is met as one that
\* came since.
Ages ==
    /\ young
    /\ young' = FALSE
    /\ dropped' = (dropped \/ row.at = "none")
    /\ UNCHANGED <<Life, answer, Path, asks, Known, deaf, wanted, began, lost, unowed, spent>>

\* A subscriber begins that wants none of the tokens that stand.
Hears ==
    /\ deaf /\ spent.subs < Subscribers
    /\ Spend("subs")
    /\ deaf' = FALSE
    /\ unowed' = unowed \cup (Tokens \ (fresh \cup row.lines
                                            \cup {chan[i].what : i \in {j \in DOMAIN chan :
                                                                   chan[j].kind = "token"}}))
    /\ Takes(Listens(row))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, young, wanted, began, dropped,
                   lost>>

\* One begins that wants them, and asks under an id of its own.
Subscribes ==
    /\ spent.subs < Subscribers
    /\ LET nth == spent.subs + 1
       IN /\ wanted' = wanted \cup (IF SubKeys THEN {nth} ELSE Tokens)
          /\ \/ /\ alive /\ link
                /\ asks' = Append(asks, Ids + nth)
                /\ spent' = [spent EXCEPT !.subs = nth]
             \/ /\ alive /\ link /\ spent.losses < Losses
                /\ spent' = [spent EXCEPT !.subs = nth, !.losses = @ + 1]
                /\ UNCHANGED asks
             \/ /\ ~alive \/ ~link
                /\ spent' = [spent EXCEPT !.subs = nth]
                /\ UNCHANGED asks
    /\ deaf' = FALSE
    /\ Takes(Wants(row))
    /\ UNCHANGED <<Life, answer, Path, same, behind, heard, young, Past>>

Ask ==
    /\ row.at = "in"
    /\ (row.state = "to ask" /\ row.used < Beat) \/ (row.state = "no way" /\ row.again)
    /\ LET id == (row.id % Ids) + 1
           tokens == row.tokens /\ ~deaf
           asked == IF ~tokens THEN {} ELSE IF CoveredOnly THEN row.lines \ Hidden ELSE row.lines
       IN /\ Takes([row EXCEPT !.state = "waiting", !.again = FALSE, !.id = id, !.asked = asked,
                               !.last = FALSE,
                               !.used = IF @ < Beat THEN @ + 1 ELSE @,
                               !.since = IF row.state = "no way" /\ row.used >= Beat THEN 1
                                         ELSE @ + 1])
          /\ \/ /\ alive /\ link
                /\ asks' = Append(asks, IF tokens THEN id ELSE -id)
                /\ UNCHANGED spent
             \/ /\ alive /\ link /\ spent.losses < Losses
                /\ Spend("losses")
                /\ \/ UNCHANGED asks
                   \/ /\ tokens /\ Apart # {}
                      /\ asks' \in {Append(asks, WithoutApart(id)), Append(asks, ApartAlone(id))}
             \/ /\ ~alive \/ ~link
                /\ UNCHANGED <<asks, spent>>
    /\ unheard' = IF link \/ unheard = Beat THEN unheard ELSE unheard + 1
    /\ UNCHANGED <<Life, answer, link, chan, gap, missed, other, same, behind, heard, Beside>>

\* Nothing of either is on its way to the other.
Still == chan = <<>> /\ asks = <<>> /\ answer = NoAnswer

WindowOver ==
    /\ row.at = "in" /\ row.state \in {"waiting", "awaited"} /\ Still
    /\ Takes(Over(row))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, Beside, spent>>

WindowOverEarly ==
    /\ row.at = "in" /\ row.state \in {"waiting", "awaited"} /\ ~Still /\ spent.early < Early
    /\ Spend("early")
    /\ Takes(Over(row))
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, Beside>>

\* The lease the beat began in is over: no ask of it is left to make. Of a member that waits for none
\* but was known to answer whole since the last, by a word behind its window, the asks go on.
BeatOver ==
    /\ LeaseRestarts /\ row.at # "doubt" /\ row.used > 0
    /\ (row.state = "no way" /\ ~row.again) \/ (row.state = "to ask" /\ row.used >= Beat)
    /\ LET anew == [row EXCEPT !.used = 0, !.since = 0]
       IN Takes(IF row.state = "to ask" THEN ToAsk(anew)
                ELSE IF BacksOff /\ row.answers THEN [row EXCEPT !.again = TRUE, !.since = 0]
                ELSE [anew EXCEPT !.again = row.answers \/ ~BeatEnds])
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, Beside, spent>>

\* The lease of a life that may be over ends its lines that no word stood by since. Of a member that
\* is sure to answer whole, its answer does.
FormerEnd ==
    /\ row.leased
    /\ IF row.named THEN /\ row.state = "right" /\ row.doubted
                         /\ Takes(ToAsk([row EXCEPT !.missing = TRUE, !.leased = FALSE]))
       ELSE /\ ~row.late
            /\ Takes([Less(row, row.former) EXCEPT !.former = {}, !.older = {},
                                                   !.leased = FALSE])
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, Beside, spent>>

\* The member's lease runs out: its tokens are told gone, and the row is kept.
Suspect ==
    /\ row.at = "in" /\ chan = <<>> /\ (~alive \/ ~link)
    /\ row' = [row EXCEPT !.at = "doubt", !.again = FALSE, !.told = {}]
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, cut, rash, Beside, spent>>

\* Under the other value of the setting the asker's own link, lost, does so at once.
LinkEnds ==
    /\ ~AtLeaseEnd /\ row.at = "in" /\ alive /\ ~link
    /\ row' = [row EXCEPT !.at = "doubt", !.again = FALSE, !.told = {}]
    /\ rash' = (rash \/ row.told \cap up \cap heard # {})
    /\ UNCHANGED <<Life, answer, Path, asks, same, behind, heard, cut, Beside, spent>>

\* The store gives the row to another node.
GiveAway ==
    /\ row.at = "doubt"
    /\ row' = [NoRow EXCEPT !.id = IF NumberKept THEN row.id ELSE 0]
    /\ same' = FALSE
    /\ behind' = 0
    /\ heard' = {}
    /\ dropped' = (dropped \/ began)
    /\ UNCHANGED <<Life, answer, Path, asks, cut, rash, Session, began, lost, unowed, spent>>

-----------------------------------------------------------------------------
Next == \/ \E i \in Tokens : Declare(i) \/ End(i)
        \/ Hear \/ Answer \/ GetsRoom \/ Die \/ Restart
        \/ Cut \/ Heal \/ Rejoin \/ OtherAsks
        \/ CountAhead \/ BehindItsLife \/ SaidElsewhere \/ EndElsewhere
        \/ Read \/ ReadElsewhere \/ HoleBeside \/ ReadJoin \/ LateJoin \/ JoinAside
        \/ AddressEnd
        \/ Ask \/ WindowOver \/ WindowOverEarly \/ BeatOver \/ FormerEnd \/ Suspect
        \/ LinkEnds \/ GiveAway
        \/ ReadOpening \/ LoseOpening \/ OpeningLags
        \/ Ages \/ Hears \/ Subscribes

Spec == Init /\ [][Next]_vars

\* What a node does as it hears and what a lease does happen. What a program does, a loss, a cut, a
\* death and the store's need of a row need not, and nothing waits for the session to age.
LiveSpec == /\ Spec
            /\ WF_vars(Hear) /\ WF_vars(Answer) /\ WF_vars(Read) /\ WF_vars(ReadJoin)
            /\ WF_vars(Heal) /\ WF_vars(AddressEnd) /\ WF_vars(Ask) /\ WF_vars(WindowOver)
            /\ WF_vars(BeatOver) /\ WF_vars(FormerEnd) /\ WF_vars(Suspect)
            /\ WF_vars(LinkEnds) /\ WF_vars(ReadOpening)

-----------------------------------------------------------------------------
\* No token is told gone while its member stands and declares it, once it was heard to.
NoneCut == ~cut

\* None is told gone for a cut that its member's lease outlasts.
NoneRash == ~rash

\* A member heard again has every token the row holds of its life told, with no answer waited for,
\* but those nobody was told of.
BackAtOnce == row.at = "in" => (row.lines \ (row.former \cup row.old)) \subseteq row.told

\* A member that says the number of its life has no token of the life before told, once a JOIN of it
\* was read, but those said since the last JOIN of that life, which an ask will tell.
NoneOfBefore ==
    row.named /\ same /\ row.at = "in" => row.told \subseteq heard \cup row.kept \cup row.former

\* A member is asked no more than a beat's asks without a whole answer or a lease between.
RestsApart == row.since <= Beat

\* The words of the member that were not heard and are found by the next.
OnItsWay ==
    \/ chan # <<>> \/ gap \/ other \/ behind + missed # 0
    \/ row.adrift \/ row.short \/ row.late

\* A line that is sure is a token the member declares, once nothing of the member's is on its way.
\* By two addresses its words come in no order, and an ask that is still to end tells.
SureHeld ==
    alive /\ same /\ row.at # "none" /\ ~(TwoPaths /\ row.tokens) /\ ~OnItsWay
        => row.sure \subseteq up

\* Where the count the member says and the one the asker made are one and nothing is asked, the copy
\* is what the member declares, once no line is of a life that may be over.
CountTells ==
    /\ alive /\ same /\ row.named /\ row.at = "in" /\ row.state = "right"
    /\ ~row.partial /\ ~row.adrift /\ row.former = {}
    /\ chan = <<>> /\ ~other /\ behind + missed = 0 /\ raised # "raised"
    => row.lines \ Hidden = up \ Hidden

\* A token some subscriber asked for is told, once the copy is right and nothing is under way.
WantedHeld ==
    /\ alive /\ link /\ same /\ row.at = "in" /\ row.state = "right"
    /\ class \in {"both", "pico", "named"}
    /\ ~OnItsWay /\ asks = <<>> /\ answer = NoAnswer
    => (up \cap wanted) \ Hidden \subseteq row.told

\* A member is asked for its tokens only where one may be missing: a word of it was lost or dropped,
\* its life was read as another's, or a subscriber waits for them. An ask has nodes of zenoh-pico
\* open their transports with each other again.
AskedForCause ==
    row.tokens =>
        \/ dropped /\ (row.missing \/ ~row.partial)
        \/ wanted # {} /\ row.partial
        \/ other \/ lost
        \/ TwoPaths /\ spent.cuts + spent.closes > 0
        \/ ~row.named /\ (spent.here > 0 \/ (spent.quiet > 0 /\ ~row.apart))
        \/ row.named /\ spent.deaths > 0
        \/ \E what \in DOMAIN spent \ {"deaths", "cuts", "subs", "quiet", "here", "closes"} :
                spent[what] > 0

\* The tokens a member that can be asked declares are told, and of any other those heard of, but
\* those that stood before it was met and no subscriber asked for.
Returns ==
    <>[](deaf \/ (IF class \in {"both", "pico", "named"} THEN (up \ Hidden) \ (unowed \ wanted)
                  ELSE (up \cap heard) \ (unowed \ wanted)) \subseteq row.told)

\* What ended is told gone: of a member that knows both parts, or is known to say its tokens in an
\* answer, each token; of any other those of a life that is over.
Buried ==
    <>[](deaf \/ row.told \subseteq
           (IF ~alive THEN {}
            ELSE IF class \in {"both", "named"} \/ (class = "pico" /\ row.answers)
            THEN up \cup (Hidden \ fresh)
            ELSE Tokens \ fresh))

\* It does not hold of a node of zenoh-pico that never said a token in an answer: the end it said of
\* its last token was lost, and it answers with nothing, as one does that hides its tokens.
BuriedUnmarked == <>[](alive /\ class = "pico" => row.told \subseteq up \cup (Hidden \ fresh))

\* No beat after another is asked for ever, whatever the member says to an ask: it is right, or asked
\* no more, or past the one beat it had, where GroupAskBeat says how far apart its asks are.
Rests == <>[](row.at = "in" => \/ row.state = "right"
                               \/ row.state = "no way" /\ ~row.again
                               \/ row.used >= Beat)

-----------------------------------------------------------------------------
\* Nothing a life said is held once the JOIN is read that the next one begins with, whatever number it
\* states and whatever was heard ahead of it. Of a node that says the number of its life NoneOfBefore
\* tells what is.
BeganAfresh ==
    [][ReadOpening /\ row.at # "none" /\ ~row.named => row'.lines = {}]_vars

\* A JOIN a life begins with has the asker hold the life held for gone, and it may be wrong.
Service == INSTANCE GroupTokenService WITH
    live <- up \cap heard,
    held <- row.told,
    doubt <- (row.at = "doubt" \/ opening = "over")

Refines == Service!Spec

=============================================================================
