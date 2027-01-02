# TLA+ models of what a node of a group knows of the others' tokens

Status: design, 2026-12-31, the day the owner approved the structure. No build holds the whole of it
yet, and each step of the code waits for its part here. A run that holds has its state count in
`models.json` once TLC has run it; one without a count is not measured yet at its present text.

A node of a group hears what the others say and is told by nobody that it missed a word. It has to
answer three questions of each other node, and the design keeps one table for each: does it stand, is
it the life known before, and does what it said still hold. The models here are of the places where those
tables meet something they do not decide: the member itself, the time its asks take, the nodes that
hear an ask meant for another, and a store with fewer rows than nodes. One member can be modelled
alone because no cell of its table reads another member; what the others do to it is that its row may
be given away while it is in doubt, and that their asks are answered too.

This directory has its own manifest, judged by `sce-codegen formal models` (SCE ADR 0146) as the
others of `docs/formal` are.

## 1. Files

| File | What it is |
|------|------------|
| `GroupTokenService.tla` | The promise: a token told alive was declared, and one that stands is told gone only as its whole node comes to be doubted. |
| `GroupMemberKnowledge.tla` | One member and the row held of it: its lives, the copy of its tokens, the asks and their beat. `Refines` checks it against the promise. Its head says what it takes as given. |
| `MemberChart.tla`, `MemberChartFlat.tla`, `MemberChartAssumptions.tla` | The chart of a member, `sources/session/proposed/group_member.scxml`, as SCE writes its model; `scripts/formal/regen-transport-models.sh` writes them, never a hand. The code is generated of the same document. |
| `GroupMemberChart.tla` and its `.cfg`, `_without_entry_order`, `_below_queue_cutoff` | The chart given each event of the engine with each data it may carry. It keeps SCXML's order and its queue holds what it raises. `ChildrenExitFirst` is not checked: the chart has no final state and each of its transitions leaves a state for one beside it, so none leaves a parent, and the run without `ExitOrder` would hold as this one does. |
| `GroupMemberAsChart.tla` | Joins the two: at each step of `GroupMemberKnowledge` the chart is given the events of it, and must come to the same row and wait for the same time. The end of the part of an answer that is of what a node declares beside its tokens (`sweep_rest`) is outside it where the ask was for its tokens too, and only `GroupMemberChart` walks it. |
| `GroupMemberNumbers.tla` | What a JOIN says of the life by the numbers held at two addresses, which the others take as given: the rule of `member_life.scxml` and `member_join_was.scxml` on a small ring, against what was the case. |
| `GroupMemberNumbers.cfg`, `_any_start`, `_counts_apart`, `_counts_near` | A node of one count, its lives beginning at 0 or at any number, and one of zenoh with two links to the group, which counts apart at each, from numbers far from one another or near. |
| `GroupMemberNumbers_by_chance.cfg`, `_counts_near_quiet` | Violates: a life that begins near a number that is held, and a node of two counts near one another that says nothing at one (section 3). |
| `GroupMemberKnowledge_live_named*.cfg` | A member that says the number of its life, alone and among lives of the other classes; `_lag` one whose JOIN says a count from before its last change. |
| `GroupMemberKnowledge_live_named_full.cfg` | Such a member with no row for the asker, which answers none of its asks till it gets one, if it does. |
| `GroupMemberKnowledge_live_strays*.cfg`, `_live_ghosts.cfg` | A word heard by another address than its member was met at last: one of this life, and one of the life before. |
| `GroupMemberKnowledge_live_turns.cfg`, `_live_turns_deaf.cfg` | A member that counts apart at each of two addresses, as one of zenoh with two links to the group: the numbers each of its JOINs goes on from are those of its own address; `_deaf` where no subscriber hears tokens till one begins. |
| `GroupMemberKnowledge_live_unkeyed.cfg`, `_live_beside.cfg` | A token on a key whose number was not heard, and a number missing of a channel no token goes by. |
| `GroupMemberKnowledge_live_began*.cfg`, `_began_alike.cfg` | A life that says as it begins that what was heard before is over, in one datagram with its first JOIN: heard in its turn, late or not at all; `_alike` where its first number follows the last one heard. |
| `GroupMemberKnowledge_live_apart.cfg` | A token on a key no wildcard meets, whose ask has a datagram of its own: that one lost, or the other, or its answer. |
| `GroupMemberKnowledge_live_rejoin*.cfg` | A member that is cut off and joins again in the life it was in; `_lives` beside one that starts anew. |
| `GroupMemberKnowledge_live_subscriber*.cfg`, `_live_deaf.cfg` | A subscriber that begins: in a session that was there after the member, and in one that heard no tokens before. |
| `GroupMemberKnowledge.cfg`, `_cut`, `_hidden` | What is never to happen, under a loss, a cut, a life that ends, and a token no ask covers. |
| `GroupMemberKnowledge_live*.cfg` | What is to happen in the end, one bound opened at a time; one without the fairness, which violates. |
| `GroupMemberKnowledge_alike.cfg`, `_far.cfg`, `_asks_all_lost.cfg`, `_unmarked.cfg`, `_first_elsewhere.cfg` | Violate: the bounds of what is kept (section 3). |
| `GroupMemberKnowledge_named_alike.cfg` | The first of those, of a member that says the number of its life: kept. The second has no such run: a JOIN that says a life is not judged by how far its numbers are, and a word whose numbers are too far to read is one lost, which the count of the next JOIN tells. |
| `GroupMemberKnowledge_at_once.cfg`, `_live_at_once.cfg` | The other value of the setting `token-end-on-link-loss`: what it gives up, and that all else holds. |
| `GroupAskBeat.tla` | When the asks of one member are made, in ticks, and how soon its copy is right. |
| `GroupAskBeat_known.cfg`, `_full.cfg`, `_answers_again.cfg` | A member known to answer whole, which is asked on behind a beat with no answer: through a cut, with no row for the asker, and as its answers are heard again. |
| `GroupAskBeat_last_*.cfg`, `_sooner.cfg`, `_short_beat.cfg`, `_answers_again_sooner.cfg` | Violate: the times are the least that do. |
| `GroupAskBeat_full_beat_anew.cfg` | Violates: a beat begun anew for each that had no answer, four asks a lease for as long as the member has no row. |
| `GroupAskHarm.tla` | The asks, beside a node of zenoh-pico and two that share a list of key numbers, one of which answers nothing. |
| `GroupAskHarm_number_in_a_list.cfg` | Violates: the promise of the deployment the form of the ask stands on. |
| `GroupAskAlike.tla` | What an ask costs three nodes of zenoh-pico, two of which number a token alike. |
| `GroupRowService.tla` | The promise of the store: an ample table that may forget a node in doubt. |
| `GroupRowStore.tla` | Two rows for three nodes. `Refines` checks it against that promise. |
| `*_without_*.cfg` | One part taken out each; the tables below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

Of one member (`GroupMemberKnowledge`):

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `FrameReturns` | a frame of a member in doubt is as good a proof of it as a JOIN | the token it said missing for good, since its number was moved on (`Returns`) |
| `AskNamed` | a Final counts for the ask whose id it says | a token said ahead of the last ask told gone (`NoneCut`) |
| `HoleSpoils` | an answer a datagram is missing in ends nothing | the token that was in it told gone (`NoneCut`) |
| `WholeKnown` | the Final of a member that never answered with a token ends nothing | the token of a member that ends an ask and says none told gone (`NoneCut`) |
| `LateCounts` | a whole Final that comes after its window still counts, as long as no hole and no other ask came between | a token whose end was lost told for good (`Buried`) |
| `AsksAgain` | the second part, whose Final is always whole | the same, of a member that never said a token in an answer (`Buried`) |
| `CoveredOnly` | a whole answer ends only what its key covers | a token of another key told gone (`NoneCut`) |
| `PartWhole` | the first part of an answer ends as every ask of that part was answered to its end: a key no wildcard meets is asked for by a datagram of its own, which may be lost alone | a token on such a key told gone by the end of the other ask, and never again of a member that says none of its own accord (`NoneCut`) |
| `PutAgain` | a member back from doubt has its tokens told at once | one the row holds and does not tell (`BackAtOnce`) |
| `BackAsks` | and is asked, unless its copy was right | a token missing for good whose every ask the cut link swallowed (`Returns`) |
| `PassedAsked` | a life that begins past its first number is asked | a token it said before missing for good (`Returns`) |
| `FirstTrusted` | one that begins at it is not | an ask where nothing is missing (`AskedForCause`) |
| `StoodTrusted` | one that was there before the session is asked for no token nobody wants | the same (`AskedForCause`) |
| `OnceMet` | a node met is asked once, behind its JOIN, whatever answer was on its way | the end of an answer whose tokens came ahead of the JOIN taken for a whole one (`Returns`) |
| `DoubtAsked` | a life that was doubted and goes on is asked | a token whose word was read as the other life's missing for good (`Returns`) |
| `RestSettles` | and once an answer ended, though it was for no token, as that is all a session none of whose subscribers hears tokens asks for; what may be missing of them stays known for the one that will hear | the member asked again behind each of its JOINs, where it counts apart at each of two addresses (`Rests`) |
| `HoleUnsures` | a hole leaves no line sure, whatever ask is due | a line sure that its node ended (`SureHeld`) |
| `OwedAsked` | the answer owed to a subscriber is asked for as it does not end | the token missing for good, the subscriber's ask lost (`Returns`) |
| `OneAwaited` | and at once where another subscriber asks beside it, as an end does not say whose ask it is of | the token of the one told to nobody, the end for the other taken for both (`WantedHeld`) |
| `HeardAsks` | a node that may have ended a token is asked as a subscriber begins to hear them | that token told for good (`Buried`) |
| `LateCancels` | a number that follows the one held takes back the doubt of a late JOIN | a token told gone that stands (`NoneCut`) |
| `OlderKept` | but not the end of the lines of a life before that one | a line of a dead life held as one of the member that is back (`BackAtOnce`) |
| `FramesProve` | the life a JOIN begins is proved by a frame of it and by no other JOIN, so the numbers held before it are kept till then | a token told gone that stands, behind two JOINs that came late (`NoneCut`) |
| `BeginsEnds` | a JOIN a life begins with ends what the life held before said, whatever number it states: a life states none as it begins that was heard of it | a token of the life that is over told for good, where the numbers of the next follow its (`Buried`) |
| `BeginsUnproved` | and what those before it said, where the one held is known by a JOIN alone | a token of a life that is over held after that JOIN, till its lease ends (`BeganAfresh`) |
| `EndedAsked` | and the one held is asked if it goes on, the JOIN having come behind a word of its own life | its token told gone and never again (`Returns`) |
| `BeatEnds` | a member that gives no whole answer is asked no more | asks without end (`Rests`) |
| `BacksOff` | and one known to is asked on behind its beat, each time further off, and has no other for want of an answer | a beat behind each that had no answer, without end (`Rests`) |
| `HoleKeepsBeat` | a hole does not set the beat back | more asks than a beat has within its lease (`RestsApart`) |
| `LeaseRestarts` | the end of its lease does | a member never asked again, its beat used up before the token was declared (`Returns`) |
| `LifeBeats` | and another life has a beat of its own | a new life left with the one ask the dead one did not use, and that lost (`Returns`) |
| `LastOutlasts` | the last ask of a beat comes a lease or more after the first | a whole beat swallowed by a cut that no lease noticed (`Returns`) |
| `AddressHoles` | of a member that says no count, an address that ends while another stands is a hole, and so is the return of one that stood at two | the token said by it missing for good (`Returns`) |
| `ApartTrusted` | but one another life stands at now, that was met last elsewhere, is none: the life before said its words there | an ask where nothing is missing (`AskedForCause`) |
| `NumberKept` | the ids of asks are the session's, not the row's | the Final of an old answer taken for that of a new ask (`NoneCut`) |
| `MarkNamed` | only a token under the id of the asker's own last ask is the mark (below) | a node that answers an ask of another form with tokens and this one with none, its token told gone (`NoneCut`) |
| `EndsWhereMet` | the end of a token ends it by the address its node was met at last; by another it is asked about | a live token ended by a word of the life before (`NoneCut`) |
| `SaidWhereMet` | and a token heard by another address may be of the life before: it ends as its lines do, or its member is asked | a token of the life before told (`NoneOfBefore`) |
| `OursAnywhere` | but one in the answer that is waited for is of this life, wherever it was heard | a token that stands told gone by the end of that answer (`NoneCut`) |
| `UnreadAsked` | a word on a key whose number was not heard is a hole, and is not counted | the two counts one and the copies not (`CountTells`) |

Of a member that says in its JOIN the number of its life and the count of the words it says of its
tokens unasked:

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `CountAsked` | a count past the one held is a hole, and a number missing under the same count is none | a lost token missing for good (`Returns`) |
| `CountInStep` | a word is counted as it is said, never ahead of it: a JOIN is to say the next number and the count as one | the word lost after a JOIN that said its count missing for good (`Returns`) |
| `CountedEnds` | the silence of one address of such a member is no hole, nor is its return by one of two: its next JOIN says whether a word went unheard | an ask where nothing is missing (`AskedForCause`) |
| `StandingRead` | a JOIN is read for the life and the count of a member that stands as of one that comes | a token of the life before told, of a node that started anew within its lease (`NoneOfBefore`) |
| `AgainCounted` | the count is of the words of its tokens a node says unasked, one said again and one no link took included | an end lost and a token said again beside it, the two counts one and the copies not (`CountTells`) |
| `LifeIsSession` | a node that joins again after a cut says the number of the life it was in, and its numbers and its count go on | a token told gone that stands (`NoneCut`) |
| `OtherEnds` | another number of the life ends the lines of the one before at once, but those said since its last JOIN, which an ask tells | a token of the dead life told beside the new one (`NoneOfBefore`) |
| `BeforeKept` | while the life before is remembered, its JOIN is dropped, and a word with a number missing before it is dropped too and left to the next JOIN | a live token ended by a late word of the life before (`NoneCut`) |

The classes of member are what the nodes met in the field do: `both` is one of this design; `pico` one
of zenoh-pico, and one of an earlier wz, which answers alike; `named` one of this design that says the
number of its life; `final` a node that shares a list of key numbers and ends an ask with a Final
alone, whatever tokens it holds; `mute` one that shares such a list
and says nothing to an ask.

**The mark.** A node of zenoh-pico that ended all its tokens and a node of the class `final` that holds
some answer an ask with the same bytes, one empty Final: no rule on that answer can tell them apart, and
none here tries. What tells them apart is heard earlier in the same life: the member said a token under
the id of the asker's own last ask, whose form a node with a list says no token to. With the mark an
empty Final is whole and ends what is left; without it a Final ends nothing, and the tokens stand until
the member ends them, says goodbye, is silent for its lease or lives anew. Nothing is asked to come to
have it: what that would cost is below (`OnlyMissing`).

Of the chart (`GroupMemberAsChart`): the model above is written by hand and the code is generated of the
chart, so a promise of the one says something of the other only as far as they take the same steps. Each
step is a function of the row and of what is read, and `AsTheChart` compares them at every row reached:
where it holds, the chart keeps what `GroupMemberKnowledge` keeps at the same constants. Each part of
that table the asker has a hand in is taken out of the model alone, and the two must then differ; but for
`LeaseRestarts`, without which the model has no such step to compare. No run gives the chart
`node.left`, which no member here says; a hole or an address that ends of a member in doubt, whose every
address is silent already; nor the end of the rest of an answer that is of tokens too.

The chart is not told a number, it is told what the documents beside it make of one. Behind a JOIN that
came late the next word is a little past the number held, and so near it: it reads as the life held with
some missing, and only the number held before that JOIN says that it goes on from there. So the model
gives the chart both readings of such a word, the near one and the far, and it must come to the one row
by each.

Of the numbers (`GroupMemberNumbers`):

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `LastRead` | a node back at an address goes on there only where it goes on from what it said at the last as well | one that begins again at 0 read as the life held, so what that life said ends by an answer alone (`EndsSeen`) |
| `CountsTold` | but where the numbers of the two are of one count, which lie near one another | a node of zenoh with two links, which counts apart at each: every JOIN of it read as another life, and the node asked for each (`StandsOn`) |
| `CountGoesOn` | and only where the node states no number past those held at the address itself | a node whose two counts lie near one another read as another life at each JOIN of the one behind (`CountsOn`) |

Of the time (`GroupAskBeat`): the four asks of a beat come 0, 1, 3 and 9 eighths of the lease after the
first. An answer that was swallowed by a cut may have been followed by a word of the member within the
window of the first ask, an eighth of the lease; so a last ask at 7 or at 8 eighths can be lost to the
same cut before the member is doubted, and at 9 cannot. After five eighths of a lease with nothing
lost the copy is right.

A member known to answer whole that answered none of a beat is asked on, one, two, four and eight leases
behind the last ask each time and every eight from there on: a wait that doubles to a bound, as a sender
on a shared wire backs off (Metcalfe and Boggs, Ethernet, CACM 19(7), 1976). One whose table has no row
for the asker answers nothing for as long as it stands so, and no message tells the asker that, so the
asks neither end nor come four to a lease (`Thins`). One that answers again is right within eight
leases with nothing lost, and no sooner (`_answers_again_sooner`): a hole, its return or another life
begins a beat of its own before that.

Of the asks (`GroupAskHarm`):

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `Numbered` | an ask names its key by a number declared beside it, whoever was met | a node not met yet silenced (`Harmless`) |
| `GetNumbered` | so does that of a program's get | a node silenced (`Harmless`) |
| `Undeclared` | the datagram of an ask takes the number back behind it | the number written down in a node of zenoh-pico, once more for each ask (`NothingKept`) |
| `NoReplay` | a subscription says its ask no second time as the link is back | a node silenced (`Harmless`) |
| `AskBack` | a hole and the link come back are asked for | a token missing for good (`ReturnsHarmlessly`) |
| `OwnTime` | the ask of a member ends by time, whatever the others said | asks without end beside a node that says nothing to one (`Rests`) |

Of the nodes of zenoh-pico that hear them (`GroupAskAlike`). Such a node keeps the tokens of the others
by their number alone, and each session of it numbers its own from one: a third that hears two of them
say their tokens opens its transport again and tells the one it held gone. Each ask has both say them.

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `OnlyMissing` | an ask is made where a word may be missing, and at no token that was heard | a token that stands told gone by a node of zenoh-pico, with nothing lost (`PaidByLoss`) |
| `AskBack` | one is made there | a token missing for good (`Returns`) |

Of the store (`GroupRowStore`):

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `Standing` | the row of a node that stands is given to nobody | it given away (`StandingKept`) |
| `InOrder` | a free row first, then one past its time, then one still kept | one still kept given beside a free one (`KeptLast`) |
| `Drops` | a row given away takes nothing along | a node that holds another's tokens (`Refines`) |

## 3. What the protocol cannot keep

- **The same life.** A life is one session of a node: it goes on where the node was cut off and joins
  again, and ends where it starts anew. Nothing on the wire says which life a node is in, so the asker
  reads it from the distance of two numbers, unless the node says the number of its life. A new life
  whose first number follows the last one heard is taken for the old one (`Alike`), and one that stands
  and is heard after very many numbers for a new one (`Fars`). Each has a run that shows the harm. A
  number of the life in the JOIN, as the `instance_id` of NORM (RFC 5740, section 4.2.1), takes both
  away (`_live_named*`, `_live_rejoin_lives`). What is left of it there: under a first number that
  follows the last one heard, a token no ask covers, said ahead of the first JOIN that is heard, ends
  with the life before until it is said again. A node of this design that says none takes the first away
  as well, where the datagram its life begins with is heard (`_began_alike`).
- **The datagram a life begins with, late.** Of a node that says no number of its life, one that comes
  behind a word of its own life reads as that of the next. Its tokens are told gone, and told again as it
  is heard next and asked (`EndedAsked`).
- **What a node said by another address.** A JOIN that says the first number there is says it of its own
  address. A node heard first by one address, that said a token by another where it was lost, is not
  asked (`_first_elsewhere`).
- **What another life said where it was not met.** Of a node that says no number of its life, an address
  that falls silent is not asked about once the node was met in another life elsewhere (`ApartTrusted`):
  most often the life before stood there alone. So a word of the new life that was lost there is not
  found, unless a JOIN of that life was heard from the address, too, before it ended.
- **A JOIN that comes late of a member heard by one address alone.** Its life is proved by no frame yet,
  so the lines of what it answered there end with the lease the late JOIN gave them, till it is asked.
- **A death told from a silence.** A cut longer than the lease tells the tokens of a node that stands
  gone, and they are told again as it is heard. No shorter one does, unless the setting says that the
  loss of the link is told at once (`NoneRash`).
- **Every ask lost.** A member that says nothing to an ask looks like one whose answers are all lost,
  and the asks of the first must end. So a member that never answered with tokens, and of which each
  ask of a beat came to nothing, stays as it is until a number of it is missing again
  (`_asks_all_lost`). One loss may spoil two asks: the answer it took, and the next, which shows it.
- **A member with no row for the asker.** It hears no ask, and nothing it says tells the asker so. A word
  of its that was lost is known once it has a row and is asked next, eight leases later at the most, or
  says more by which a hole is found. Where it starts anew and still has none, a token the life before
  said behind its last JOIN is held on, as an answer alone tells whose it was (`OtherEnds`).
- **A lost end of a member without the mark.** Its Final is the one a node that hides its tokens gives.
  A member that knows the second part is told apart by it. One of zenoh-pico may end its last token,
  that word lost, before any ask found it with one. What is heard then is what a `final` node with a
  live token gives, so no rule that ends none of those closes it: the token stands until that life ends,
  and `Buried` says no more than that of it (`_unmarked`). An ask at each token of such a node would
  leave fewer of these, and is not made (`OnlyMissing`).
- **What an ask costs zenoh-pico.** One made for a word that is missing, or of a node met, does it too:
  without it the token would be missing for good. `PaidByLoss` counts them against what was lost.
- **An ask of another form under the same id.** The mark stands on no other node's ask of a form that
  names no key having the id of this asker's last one while its answer is heard.
- **The number of the ask in a list.** `Harmless` stands on no node of the group holding it.

- **A life that begins near a number held.** A node that says no number of its life, and begins at any
  number, may begin near one it left at an address: it is read as that life there, once in 2048 on a ring
  of 28 bits (`GroupMemberNumbers_by_chance`). As often two counts of one node lie near one another, and
  a JOIN of the one behind that says nothing new reads as a life that begins: it is asked, and what it
  answers stands (`GroupMemberNumbers_counts_near_quiet`).
- **A first JOIN that is lost.** A node that begins again and is first heard, at an address it left, by a
  JOIN that states a number past those held there is read as the life it had there. The models take the
  first word heard of a life to be the JOIN it begins with.

## 4. How the models are bounded

A step of loss, of a cut, of a death and the like is used up after the count its configuration gives.
Numbers are only compared, so a word says whether one is missing before it and no more. A datagram is
lost as it is said, since the asker sees no difference. Only `GroupAskBeat` has a clock. In the others a
step that waits for a window, a lease or a beat may come at any moment the times allow, and what the
times allow is stated in the head of each module. What holds here holds at the sizes the configurations
give; the walks of the code and its recorded runs are for the rest.
