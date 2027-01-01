// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Each test case of the suite run in memory over a made implementation: to `pass` where it does as
//! the protocol says, and to another verdict for each thing it does otherwise.

use std::collections::BTreeSet;
use std::time::Duration;

use sce_rust_runtime::json;
use sce_rust_runtime::test::{
    Clock as RunsOn, Instant, LogKind, RecordingAdapter, SystemAdapter, TestCaseResult,
    TestCaseRun, TestLogEvent, TestSystemFailure,
};
use wz_codegen_build::data_dir;
use wz_conformance_lt::adapter::Asked;
use wz_conformance_lt::clock::instant_of;
use wz_conformance_lt::stream_link::Closed;
use wz_conformance_suite::expected;

use crate::catalog::tests::{environment, pics};
use crate::catalog::{cases, prepare};
use crate::{At, Cancel, Clock, ComponentEnd, Outcome, Over, Pics, PicsAnswer, Record, Verdict};

use super::*;

mod member;
mod pair;
mod router;

use member::Member;
use pair::Pair;
use router::Router;

/// The faults, by name: a test case's file of `conformance/suite/ats/expected` names those the case
/// is run over.
macro_rules! faults {
    ($($(#[$says:meta])+ $name:ident,)+) => {
        /// What a made implementation, or its upper tester, does otherwise than the protocol says.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Fault {
            /// It does as the protocol says.
            None,
            $($(#[$says])+ $name,)+
        }

        /// Each fault after its name, in the order of the names.
        const FAULTS: &[(&str, Fault)] = &[$((stringify!($name), Fault::$name)),+];
    };
}

faults! {
    /// It adds one to the distance of a queryable it declares for another face.
    AddsHop,
    /// It answers with a put of nothing where its user answered with a delete.
    AnswersDeleteAsPut,
    /// It answers an Interest with what it matches of the kinds it does not ask for, too.
    AnswersEveryKind,
    /// It answers an Interest with the first of the kinds it asks for alone.
    AnswersFirstKind,
    /// It answers an Interest with each declaration twice, under two ids.
    AnswersInterestTwice,
    /// It answers no Interest.
    AnswersNoInterest,
    /// It answers under another id than the Request's.
    AnswersOtherId,
    /// It answers one reply twice.
    AnswersTwice,
    /// It answers a Request that reaches none of its queryables before it ends it.
    AnswersUnmatched,
    /// It answers an InitSyn with an InitSyn of its own.
    AnswersWithInitSyn,
    /// It asks once in each of its own leases whether something came since it last asked, and ends the
    /// link where nothing did, whatever lease its peer stated.
    AsksEachOwnLease,
    /// It asks once in each lease its peer stated whether something came since it last asked, and ends
    /// the link where nothing did.
    AsksEachStatedLease,
    /// It says of a put to drop that it blocks.
    BlocksDropped,
    /// It says of a put to drop of another priority than the default one that it blocks.
    BlocksRanked,
    /// It writes a key expression its user gave otherwise in canon form.
    Canonizes,
    /// It sends its Close before the last put it was given.
    ClosesFirst,
    /// Its Close is of another reason than generic.
    ClosesOtherReason,
    /// It closes the session and sends no Close.
    ClosesUnsaid,
    /// It holds that sequence numbers of 8 bits begin again after 255.
    CountsEveryBit,
    /// It numbers its Fragments apart from its Frames.
    CountsFragments,
    /// It counts the lease its peer stated from the opening of the session, whatever comes after.
    CountsFromOpen,
    /// It counts a KeepAlive as a Frame.
    CountsKeepAlive,
    /// More than one message of its own is on its way as it reads the Close of its peer.
    CrossesClose,
    /// It leaves the last Fragment out of the message its Fragments carry.
    CutsFragments,
    /// It reads the low 32 bits of a length that does not fit in them.
    CutsLengths,
    /// It declares each of several queryables on one key expression to a face apart.
    DeclaresEach,
    /// It declares the first of its entities and no other.
    DeclaresFirstAlone,
    /// It declares every entity under two ids to a peer that did not ask, and undeclares both.
    DeclaresTwice,
    /// It declares every entity to a peer that did not ask, which it may.
    DeclaresUnasked,
    /// It declares to an Interest what the Interest does not match, too.
    DeclaresUnmatched,
    /// It declares each key expression whole and names it by its id alone, which is as good as
    /// after a declared one.
    DeclaresWhole,
    /// Its InitSyn is of a peer.
    DialsAsPeer,
    /// It takes nothing of a Frame after an OAM.
    DropsAfterOam,
    /// It takes nothing of the best-effort channel.
    DropsBestEffort,
    /// It drops a Reply that has a consolidation.
    DropsConsolidated,
    /// It drops a Frame of the priority 0, which is control and which no user can give a message.
    DropsControl,
    /// It indicates no reply that is an error.
    DropsErrors,
    /// It drops a network message that has an optional extension it does not know.
    DropsExtended,
    /// It drops a Fragment marked as the first of its message where one before it is missing.
    DropsFirstAfterGap,
    /// It drops what it had of a message at its last Fragment.
    DropsFragments,
    /// It drops a message whole in one Fragment.
    DropsLoneFragment,
    /// It neither sends nor gives a reply of more than 1024 bytes.
    DropsLongReply,
    /// It takes nothing of the reliable channel.
    DropsReliable,
    /// It drops what it had of a message with a Frame or a Fragment of a number it had.
    DropsUnderWay,
    /// It takes no Request of a consolidation the base does not name.
    DropsUnnamedMode,
    /// It takes no Request that leaves its target unsaid.
    DropsUntargeted,
    /// It gives up no message in the middle: one its link has no room for whole, it drops.
    DropsWhole,
    /// It drops a Push on a key expression that has a character of more than one byte.
    DropsWideText,
    /// It answers an Interest with the asker's own declarations too.
    EchoesOwn,
    /// It ends a Request that reached several queryables with the first query of it that ends.
    EndsAtFirst,
    /// It ends the Request of a face once one of those it sent it to has.
    EndsAtOne,
    /// It ends the Requests whose queries a queryable holds when that one is undeclared.
    EndsAtUndeclare,
    /// It holds what a face declared whose session ended with no Close.
    EndsByCloseAlone,
    /// It ends the link once the shorter of its own lease and the one its peer stated has passed.
    EndsByShorterLease,
    /// It ends a message it gives up with a last Fragment of no bytes, as a receiver may read it.
    EndsCutMessage,
    /// It ends a Request that reached several queryables with each query of it that ends.
    EndsEach,
    /// It ends what it holds of every session with that of one.
    EndsEverySession,
    /// It ends a Request before it answers it.
    EndsFirst,
    /// It ends the first Request of its peer and no other.
    EndsFirstAlone,
    /// It ends the Fragments of a message before the last of it.
    EndsFragmentsEarly,
    /// It leaves what follows a final declaration in its Frame.
    EndsFrameAtFinal,
    /// It ends a get with the first of its Requests that ends.
    EndsGetAtFirst,
    /// It gives the gets of a session it ends over a message an error of its own, and their ends.
    EndsGetByError,
    /// It ends the session it holds with a second link of the same peer that it refuses.
    EndsHeldSession,
    /// It ends the link before the lease its peer stated has passed.
    EndsLeaseEarly,
    /// Its Close at the end of a lease is of another reason than expired.
    EndsLeaseOtherwise,
    /// It ends the link with a message it gives up, as one that took a batch in part must end.
    EndsLinkAtCut,
    /// It ends its link once its session has opened.
    EndsLinkAtOpen,
    /// It ends its open at the OpenAck, with no session.
    EndsOpenAtAck,
    /// It ends its open at the InitAck, with no session, and says nothing to its peer.
    EndsOpenAtInit,
    /// It ends the link over a Push on what is no key expression.
    EndsOverIllFormed,
    /// It ends the session over an OAM.
    EndsOverOam,
    /// It ends the session over a Request of a target it does not know.
    EndsOverTarget,
    /// It ends the session over rejoined bytes that are no message.
    EndsOverUnread,
    /// It ends with a declaration of a key expression every one of the same.
    EndsSameKey,
    /// It ends a Request nobody sent beside each it ends.
    EndsStray,
    /// It ends a Request twice.
    EndsTwice,
    /// It answers a Close with none, which it need not.
    EndsUnsaid,
    /// It forgets the queries a queryable holds when that one is undeclared.
    ForgetsHeld,
    /// It holds nothing of what it declared for an Interest once it has read the one of mode final.
    ForgetsTold,
    /// It takes nothing of the reliable channel, and indicates each sample of the best-effort one
    /// twice.
    GivesBestEffortTwice,
    /// It gives a delete as a put of nothing.
    GivesDeleteAsPut,
    /// It gives the encoding of an error as the beginning of its payload.
    GivesEncodingToo,
    /// It indicates a reply that is an error as one that is a sample.
    GivesErrorAsSample,
    /// Its upper tester indicates one thing, and nothing after it.
    GivesFirstAlone,
    /// It gives every reply and every end to the first of its gets that has not ended.
    GivesFirstGet,
    /// Its cookie is the one a test case holds for another.
    GivesHeldCookie,
    /// It gives a sample on what is no key expression.
    GivesIllFormed,
    /// It gives the messages of a Frame from the last to the first.
    GivesLastFirst,
    /// It gives a sample of an attachment as one of none.
    GivesNoAttachment,
    /// It gives a query of a body as one of none.
    GivesNoBody,
    /// It gives a sample of an encoding as one of none.
    GivesNoEncoding,
    /// Its subscriber gets no sample.
    GivesNoSample,
    /// Its upper tester indicates nothing.
    GivesNone,
    /// It indicates no query and no reply.
    GivesNothing,
    /// Its upper tester indicates something else in the place of the first thing.
    GivesOtherFirst,
    /// Its upper tester indicates something else in the place of the fourth thing.
    GivesOtherFourth,
    /// Its upper tester indicates something else in the place of the second thing.
    GivesOtherSecond,
    /// Its upper tester indicates something else in the place of the third thing.
    GivesOtherThird,
    /// Its upper tester indicates three things, and nothing after them.
    GivesThreeAlone,
    /// It indicates one sample, or one reply, twice.
    GivesTwice,
    /// Its upper tester indicates two things, and nothing after them.
    GivesTwoAlone,
    /// It indicates a query that none of its queryables matches.
    GivesUnmatched,
    /// It does what a marker of a Fragment asks where no patch was agreed.
    HeedsMarkers,
    /// It sends no Request of a get while 16 others have not ended.
    HoldsFewGets,
    /// It holds 16 Interests of its peer and no more.
    HoldsFewInterests,
    /// It holds 16 key expressions of its peer and no more.
    HoldsFewKeys,
    /// It gives its user no query while 16 are not ended.
    HoldsFewQueries,
    /// It declares no more than 8 of its tokens to its peer.
    HoldsFewTokens,
    /// It answers an Interest that asks for aggregated replies with each declaration it matches.
    IgnoresAggregate,
    /// It ends the session over rejoined bytes that are no message, and does nothing a marker of a
    /// Fragment asks.
    IgnoresMarkers,
    /// It sends a message larger than its peer takes in one Frame.
    IgnoresSize,
    /// It gives the number of the Fragment it gave up a message at to the next message.
    JoinsCutMessage,
    /// It rejoins a message in Fragments over a Frame that came between them.
    JoinsOverFrame,
    /// It rejoins what came of a message a Fragment of which is missing.
    JoinsOverGap,
    /// It rejoins the Fragments of all the priorities of a channel as those of one.
    JoinsPriorities,
    /// It keeps a link with Frames of its own, and sends no KeepAlive.
    KeepsByFrames,
    /// It keeps a key expression its peer undeclared, and takes none under its id.
    KeepsExpression,
    /// It sends a KeepAlive before its Join.
    KeepsFirst,
    /// It begins a session with the Fragments the one before it left.
    KeepsFragments,
    /// It goes on telling what follows an Interest after the Interest of mode final.
    KeepsInterest,
    /// It sends one KeepAlive in each lease it stated.
    KeepsLate,
    /// It takes a Close of the link alone for none.
    KeepsLinkAlone,
    /// It sends no KeepAlive.
    KeepsNothing,
    /// It keeps the last link it took, and no other.
    KeepsOneLink,
    /// Its KeepAlive has a reserved bit set.
    KeepsReserved,
    /// It goes on with a session its peer closed.
    KeepsSession,
    /// It goes on with a subscriber that was undeclared.
    KeepsUndeclared,
    /// It knows an extension by its id alone, whatever its encoding.
    KnowsById,
    /// It knows a query by the id of its Request alone, whoever asked.
    KnowsByRequest,
    /// It states its lease in seconds, which the protocol has as well.
    LeaseInSeconds,
    /// It leaves what follows a KeepAlive in its batch.
    LeavesAfterKeepAlive,
    /// It leaves the attachment of a put, or of a reply, unsent.
    LeavesAttachment,
    /// It sends a get with no body, whatever its user gave.
    LeavesBody,
    /// It writes the body of a query with no encoding before it.
    LeavesBodyEncoding,
    /// It does not say of a queryable that it is complete.
    LeavesComplete,
    /// It sends a get with no consolidation, whatever its user gave.
    LeavesConsolidation,
    /// It says of a queryable it declares for another face that it is at no distance.
    LeavesDistance,
    /// It sends a put with no encoding, whatever its user gave.
    LeavesEncoding,
    /// It leaves its group at a Join it refuses, and joins it anew a while after.
    LeavesGroup,
    /// It is done with a session its peer closed, and leaves the link.
    LeavesLink,
    /// It names no parameters, of a get it sends or of a query it gives.
    LeavesParameters,
    /// It numbers what it sends of each priority apart, and does not say the priority.
    LeavesPriorityUnsaid,
    /// It takes back no queryable of a face that ended.
    LeavesQueryable,
    /// It sends the encoding of a put with no schema, whatever its user gave.
    LeavesSchema,
    /// It sends a get with no timeout, whatever its user gave.
    LeavesTimeout,
    /// It takes back no liveliness token of a face that ended.
    LeavesToken,
    /// It drops what came in one write behind the OpenAck.
    LosesBehindOpen,
    /// It does not hold what its peer declared.
    LosesDeclared,
    /// It closes with the last put it was given not sent.
    LosesLastPut,
    /// It does not hold the key expressions it declared itself.
    LosesNamed,
    /// The upper tester could not hold what it observed.
    LosesObservations,
    /// It makes no entity beside a session.
    MakesNoEntity,
    /// It marks every Fragment of a message as the first.
    MarksEvery,
    /// It marks no Fragment as the first of its message.
    MarksNone,
    /// A `$*` of its key expressions matches text past its chunk.
    MatchesAcross,
    /// A chunk `**` of its key expressions ends them.
    MatchesAnyEnd,
    /// A chunk `**` of its key expressions matches at least one chunk.
    MatchesNotNone,
    /// It declares a key expression just before what it puts by it, and names those of its other
    /// declarations whole.
    NamesAtUse,
    /// It names a key expression after one it declared before its last.
    NamesOneOfSeveral,
    /// It names another key expression than the user's.
    NamesOther,
    /// It names a key expression after one it did not declare.
    NamesUndeclared,
    /// It names a key expression whole, which is as good as after a declared one.
    NamesWhole,
    /// It names each character of a key expression of more than one byte by one.
    NarrowsText,
    /// It takes no undeclaration without a key expression.
    NeedsUndeclaredKey,
    /// It takes no Frame of a smaller sequence number than the last.
    NeverBeginsAgain,
    /// It does not end a Request, or a get.
    NeverEnds,
    /// The upper tester does not answer.
    NoUpperTester,
    /// Its first Frame is not of the sequence number its OpenSyn states.
    NumbersFromOther,
    /// It goes on after the largest sequence number of 8 bits.
    NumbersPastLast,
    /// It numbers what it sends of all priorities as one channel.
    NumbersPrioritiesTogether,
    /// Its InitSyn offers channels of priorities in a mandatory extension.
    OffersMandatory,
    /// Its InitSyn does not offer channels of priorities.
    OffersNoPriorities,
    /// Its OpenSyn states an initial sequence number past the largest of 8 bits.
    OpensPastLast,
    /// Its OpenSyn states an initial sequence number past the largest of 16 bits.
    OpensPastShort,
    /// It makes its session at the InitAck and sends no OpenSyn.
    OpensUnsaid,
    /// Its OpenSyn gives back another cookie.
    OtherCookie,
    /// Its OpenSyn states a lease the PICS does not.
    OtherLease,
    /// Its InitSyn states sizes the PICS does not.
    OtherSizes,
    /// Its InitSyn is of another version.
    OtherVersion,
    /// It goes on with a link its peer said nothing on for the lease the peer stated.
    OutlivesLease,
    /// A next sequence number of its Join is past the resolution.
    PassesResolution,
    /// The next sequence number of a priority of its Join is past the resolution.
    PriorityPassesResolution,
    /// It sends the first put or delete it was given and no other.
    PushesOnce,
    /// It gives a Request to all to one queryable.
    ReachesOne,
    /// It takes the body of a Push for a Put, whatever its id.
    ReadsAnyBody,
    /// It takes the first transport message of a batch and leaves the others.
    ReadsFirstMessage,
    /// It takes an extension of the reserved encoding for one of no body.
    ReadsReservedEncoding,
    /// After a Fragment went missing it takes none until a Frame has come.
    RecoversByFrame,
    /// It tells its user that a put it gave up in the middle failed.
    RefusesCutMessage,
    /// It ends its open before it refuses a peer of its own zenoh id, with a Close of the reason
    /// invalid.
    RefusesItselfAfterOpen,
    /// It refuses a peer of its own zenoh id with a Close of the reason invalid.
    RefusesItselfAsInvalid,
    /// It refuses a peer of its own zenoh id at the Open its peer sends, and not at the Init.
    RefusesItselfLate,
    /// It refuses a peer of its own zenoh id at the Open, with a Close of the reason invalid.
    RefusesItselfLateAsInvalid,
    /// It refuses a peer of its own zenoh id at the Open and says nothing.
    RefusesItselfLateUnsaid,
    /// It closes every link it accepts, at the InitSyn.
    RefusesLink,
    /// It refuses a message that has a node id, as one with an extension it does not know.
    RefusesNodeId,
    /// It refuses an optional extension it does not know.
    RefusesOptional,
    /// It refuses an InitAck, or a Frame, that has a reserved bit set.
    RefusesReservedBits,
    /// It refuses a second link of a peer with a Close of the reason invalid.
    RefusesSecondAsInvalid,
    /// It refuses a second link of a peer and says nothing.
    RefusesSecondUnsaid,
    /// It takes no member whose Join states no sizes.
    RefusesUnsized,
    /// It closes a link over the InitAck of its peer and does not tell its user.
    RefusesUntold,
    /// It holds what a client declared past the end of its session.
    RemembersPeer,
    /// It names another key expression in a Request it sends on to the last of several faces.
    RenamesToLast,
    /// It gives every entity the id of its first.
    RepeatsId,
    /// It gives every Frame the sequence number of its first.
    RepeatsNumber,
    /// It gives every Request the id of its first.
    RepeatsRequestId,
    /// It sends a Push back on the face it came from.
    RoutesBack,
    /// It sends on what comes on the first of its faces and nothing of another.
    RoutesFirstFaceAlone,
    /// It sends no Push on.
    RoutesNoPush,
    /// It sends no Response on.
    RoutesNoResponse,
    /// It sends on to the first of the faces that match, and to no other.
    RoutesToOne,
    /// It sends a Push on twice to each face.
    RoutesTwice,
    /// It sends a Push on twice to the last of the faces that match.
    RoutesTwiceToLast,
    /// It sends a Push on to a face that declared nothing the Push matches.
    RoutesUnmatched,
    /// It says the quality of service of a put that has the default one.
    SaysDefaultQos,
    /// It says of every queryable that it is complete.
    SaysEveryComplete,
    /// It says the priority of a message on the first of its Fragments alone.
    SaysPriorityOnce,
    /// It sends the timeout of a get in seconds.
    SaysTimeoutInSeconds,
    /// It sends a Request to the best matching queryable on to every one that matches.
    SendsBestToAll,
    /// It confirms and sends nothing.
    SendsNothing,
    /// It sends another payload than the user's.
    SendsOther,
    /// It sets the reserved bit 6 of a Declare.
    SetsDeclareBit,
    /// It sets the reserved bit 6 of a Del.
    SetsDelBit,
    /// It sets the reserved bit 5 of an Err.
    SetsErrBit,
    /// It sets the reserved bit 6 of a ResponseFinal.
    SetsFinalBit,
    /// It sets the reserved bit 6 of a Frame.
    SetsFrameBit,
    /// It sets the reserved bit 6 of a Reply.
    SetsReplyBit,
    /// It sends a message of its own beside a put that carries no quality of service.
    SharesBatch,
    /// It rejoins the Fragments of all its peer's channels as those of one.
    SharesFragments,
    /// It holds the sequence numbers of all its peer's channels for those of one.
    SharesNumbers,
    /// It holds all that its peer sends for one priority.
    SharesPriorities,
    /// It has one set of channels for all its sessions.
    SharesSessions,
    /// It dials and says nothing.
    Silent,
    /// It discards a message it refuses and goes on with the session.
    SkipsRefused,
    /// It sends a message after its Close.
    SpeaksClosed,
    /// It sends a message of a session on a link that has none.
    SpeaksUnopened,
    /// It sends what its user stamped with no timestamp.
    StampsNothing,
    /// It stamps a put with its user's timestamp, and a delete with none.
    StampsOnlyPuts,
    /// It stamps with a time of its own what its user gave one.
    StampsOwnTime,
    /// Its InitAck states 64 bits for the request ids of an InitSyn that leaves them unsaid.
    StatesMostIds,
    /// Its InitAck states 64 bits for each resolution an InitSyn leaves unsaid.
    StatesMostUnsized,
    /// Its Join states no patch.
    StatesNoPatch,
    /// Its puts carry no quality of service.
    StatesNoQos,
    /// Its Join states no sizes, which is as good as the default ones.
    StatesNoSizes,
    /// Its puts carry the default priority.
    StatesOtherQos,
    /// Its InitAck states the role of a peer as a router, and that of a router as a peer.
    StatesOtherRole,
    /// Its InitAck states its own request id resolution, whatever the InitSyn did.
    StatesOwnIds,
    /// Its InitAck states its own resolutions, whatever the InitSyn did.
    StatesOwnSizes,
    /// Its Join states the next sequence numbers of its priorities, too.
    StatesPriorities,
    /// It says nothing more once it has its OpenAck, to its user neither.
    StaysQuietAtAck,
    /// It says nothing more once it has its InitAck, to its user neither.
    StaysQuietAtInit,
    /// It takes the two next sequence numbers of a Join for one another.
    SwapsChannels,
    /// It takes a Join of any frame sequence number resolution for one of its own.
    TakesAnyFrameResolution,
    /// It takes the sender of any Join as a member.
    TakesAnyMember,
    /// It takes a Join of any request id resolution for one of its own.
    TakesAnyRequestResolution,
    /// It takes a Request of any target.
    TakesAnyTarget,
    /// It takes a Join of any protocol version for one of its own.
    TakesAnyVersion,
    /// It takes a Frame of every sequence number but the last one it took.
    TakesBehind,
    /// It takes an Interest of mode current alone, or of mode future alone, for none.
    TakesBothModes,
    /// It takes what the first write of a batch held for the whole batch.
    TakesFirstWrite,
    /// It takes what it had of a message its peer gave up.
    TakesGivenUp,
    /// It takes a Frame half of the sequence numbers on from the last one.
    TakesHalfOn,
    /// It sends a Request to all complete to a queryable that is not complete.
    TakesIncomplete,
    /// It opens a session with a peer of its own zenoh id.
    TakesItself,
    /// It takes a message that says no quality of service for one of the last it was told.
    TakesLastQos,
    /// It gives a reply that comes after the end of its get.
    TakesLateReply,
    /// It steps over a mandatory extension it does not know.
    TakesMandatory,
    /// It says of several queryables the smallest distance of any of them, complete or not.
    TakesNearestPartial,
    /// It takes an OpenSyn of another cookie than its InitAck's.
    TakesOtherCookie,
    /// It answers an InitSyn of another version as one of its own.
    TakesOtherVersion,
    /// It sends a Request to all complete to a queryable that matches a part of it.
    TakesPartial,
    /// It takes no Frame more than a quarter of the sequence numbers on from the last one.
    TakesQuarterOn,
    /// It takes a Frame of a sequence number it had.
    TakesRepeated,
    /// It answers an InitSyn of the reserved role.
    TakesReservedRole,
    /// It takes a second link of a peer it has a session with.
    TakesSecondLink,
    /// It takes a lease its peer states in seconds for one in milliseconds.
    TakesSecondsForLess,
    /// It takes a Frame that says no priority for one of the priority 0.
    TakesUnsaidApart,
    /// It takes a Join that states no sizes for one of its own sizes.
    TakesUnsizedAsOwn,
    /// It opens over an InitAck wider than its InitSyn.
    TakesWider,
    /// It takes zero for the zenoh id of its peer.
    TakesZeroId,
    /// It tells what follows an Interest under the Interest's id.
    TellsLaterUnderId,
    /// It tells nothing of what follows an Interest.
    TellsNothingLater,
    /// It undeclares every entity it has.
    UndeclaresAll,
    /// It names an undeclared entity by no key expression, which it need not.
    UndeclaresById,
    /// It names an undeclared entity by the key expression that names no key.
    UndeclaresEmptyKey,
    /// It undeclares another entity than its user did.
    UndeclaresOther,
    /// It undeclares an entity with the key expression of another.
    UndeclaresOtherKey,
    /// It sends a peer the undeclaration of what it declared to it for an Interest that is over.
    UndeclaresToPeer,
    /// It undeclares an entity under the id of an Interest.
    UndeclaresUnderId,
    /// It undeclares an entity and does not say so.
    UndeclaresUnsaid,
    /// It undeclares an entity it had not declared to its peer.
    UndeclaresUntold,
    /// It answers a put its link has no room for once it has.
    WaitsForRoom,
    /// Its Fragments are larger than its peer takes.
    WidensFragments,
    /// It writes what is no key expression as one its user gave.
    WritesIllFormed,
    /// It writes a key expression as its user gave it, in canon form or not.
    WritesUncanon,
}

/// A client of a pico-family build that dials when it is told to, or a peer of one that listens,
/// and the upper tester beside it.
/// Its octets are written here by hand, by no codec of the suite.
struct Implementation {
    fault: Fault,
    /// The test link it sends on.
    link: &'static str,
    /// The test links of its sessions, each of which a get goes out on.
    links: Vec<&'static str>,
    /// What it has sent and the lower tester has not taken, each with its instant.
    sent: Vec<(Instant, &'static str, Vec<u8>)>,
    /// The handle of the last entity it made.
    handle: u8,
    /// Whether it listens, and the lower tester opens the session.
    listens: bool,
    /// Whether the session that listens is a router's, and not a peer's.
    is_router: bool,
    /// Its subscribers, queryables and tokens.
    entities: Vec<Entity>,
    /// Whether it took the OpenSyn of its peer.
    established: bool,
    /// Each Interest of its peer's in what follows, by its id, with the kind it asks for and what
    /// the keys it matches begin with.
    interests: Vec<(u8, u8, String)>,
    /// The sequence number of the next Frame or Fragment it sends of each priority.
    numbered: [u8; PRIORITIES],
    /// As `numbered`, of the next Fragment of an implementation that counts them apart.
    cut: [u8; PRIORITIES],
    /// The largest sequence number of its session.
    largest: u64,
    /// The initial sequence number it states in a session of 8 bits.
    begins: u8,
    /// The largest batch its peer takes.
    peer_takes: usize,
    /// Its link keeps message boundaries, so a batch has no length before it.
    in_datagrams: bool,
    /// Whether both sides of the session stated the patch 1.
    patched: bool,
    /// Whether both sides of the session offered channels of priorities.
    of_priorities: bool,
    /// The key expressions its peer declared, each after its id.
    declared: Vec<(u8, String)>,
    /// The key expressions it declared, each after its id.
    named: Vec<(u8, String)>,
    /// The queries it indicated, in the order it gave them.
    queries: Vec<Query>,
    /// Its gets, in the order it made them.
    gets: Vec<Get>,
    /// The sequence number of the last Frame or Fragment it took of each priority, on the
    /// best-effort channels and on the reliable ones.
    taken: [[u64; PRIORITIES]; 2],
    /// The bytes of the Fragments of a message that has not ended, as `taken` stands.
    fragments: [[Vec<u8>; PRIORITIES]; 2],
    /// Whether a Frame came since the last Fragment, as `taken` stands.
    parted: [[bool; PRIORITIES]; 2],
    /// Whether a Fragment went missing and no Frame has come since.
    broken: bool,
    /// The key expression and the payload of the last put, not sent yet, of one that closes over it.
    staged: Option<(String, Vec<u8>)>,
    /// What its link still takes while its peer reads nothing, in batches. None while it reads.
    room: Option<usize>,
    /// The batches the link holds while its peer reads nothing.
    line: Vec<Vec<u8>>,
    /// The number of the command it answers once its peer reads again.
    owed: Option<u16>,
    /// The quality of service of the last Push that said one.
    told_qos: Option<u8>,
    /// The octets the first write of the next batch holds, where it leaves as two.
    first_write: Option<usize>,
    /// How many of the next batches come in one write.
    joined: u16,
    /// Whether it took a Close of its session, or ended it for a reason of its own.
    closed: bool,
    /// Whether the peer it began a session with has its own zenoh id.
    itself: bool,
    /// What it holds of the time on the link of its session, while the session is open.
    idle: Option<Idle>,
    /// How many things its upper tester was to indicate so far.
    indicated: u8,
    /// How many puts and deletes it was given so far.
    given: u16,
}

/// The time on a link, as one end of it reckons.
struct Idle {
    /// The lease its peer stated.
    lease: Instant,
    /// When the session opened.
    since: Instant,
    /// When it last took a batch of its peer.
    heard: Instant,
    /// When it last sent one.
    spoke: Instant,
}

/// The lease the made implementation states, and how often it keeps an idle link in one, which is
/// what a pico-family build answers the PICS.
const LEASE: Instant = 10_000_000;
const KEEPS_PER_LEASE: Instant = 3;

/// A subscriber, a queryable or a token of the made implementation.
struct Entity {
    handle: u8,
    /// The id of its declaration's kind, after which comes that of its undeclaration.
    kind: u8,
    /// Whether its declaration says that it is complete, which a queryable may be.
    complete: bool,
    /// The id it declared it under.
    id: u8,
    key: String,
    /// Whether it told its peer of it, and will of its end.
    told: bool,
}

/// How many priorities there are, and the one of what says none.
const PRIORITIES: usize = 8;
const DATA: usize = 5;
/// The header of the QoS extension of a Frame or a Fragment: id 1, M and a 64-bit integer.
const SAID: u8 = 0x31;

/// The congestion control of a put that waits for room.
const BLOCK: u8 = 1;
/// The flag of a Put that an encoding follows.
const ENCODED: u8 = 0x40;
/// The flag of what extensions follow.
const EXTENDED: u8 = 0x80;
/// The header of an attachment beside a Put and of the body of a Query: id 3 and a byte sequence.
const BESIDE: u8 = 0x43;
/// The header of a Del, which has no timestamp and no extension.
const DEL: u8 = 0x02;
/// The encodings the made implementation has a name for. An id is of its own choice.
const ENCODINGS: [&str; 2] = ["text/plain", "application/json"];

const EXPRESSION: u8 = 0x00;
const SUBSCRIBER: u8 = 0x02;
const QUERYABLE: u8 = 0x04;
const TOKEN: u8 = 0x06;
/// The bit 6 of a header, which is reserved in a Frame, a Declare, a ResponseFinal, a Reply and a Del.
const RESERVED: u8 = 0x40;
/// The kind of a declaration, and whether it says of a queryable that it is complete.
type Declared = (u8, bool);
/// True, in CBOR.
const TRUE: u8 = 0xf5;

/// A query the made implementation indicated.
struct Query {
    handle: u8,
    /// The handle of the queryable it was given to.
    queryable: u8,
    /// The id of its Request.
    request: u8,
    /// The test link that one came on.
    link: &'static str,
    ended: bool,
}

/// A get of the made implementation.
struct Get {
    handle: u8,
    /// The first of the two bytes of its Request's id.
    id: u8,
    /// The test links whose Requests of it have not ended.
    owed: Vec<&'static str>,
}

const ZID: [u8; 4] = [1, 2, 3, 4];
/// The time of the timestamps it makes, which takes the nine bytes of a clock's.
const STAMP_TIME: u64 = 0x6a4f_5c28_8000_0001;
/// The resolutions and the batch size of the InitSyn: 32 bits each, and 2048.
const SIZES: [u8; 3] = [0x0a, 0x00, 0x08];
const COOKIE: usize = 32;
/// The cookie TP-OPEN-2 gives back for another.
const HELD_COOKIE: &[u8; COOKIE] = b"the cookie of no InitAck at all.";

impl Implementation {
    fn says(&mut self, port: &'static str, now: Instant, octets: Vec<u8>) {
        // Nothing arrives at the instant of what it answers, and no two things at one instant.
        let last = self.sent.iter().map(|(at, ..)| *at).max();
        let at = last.unwrap_or(now).max(now) + 1000;
        if let (Some(idle), true) = (&mut self.idle, port == self.link) {
            idle.spoke = at;
        }
        self.sent.push((at, port, octets));
    }

    /// When the lease its peer stated ends, and when its link is to be kept, where nothing comes and
    /// nothing goes before. Neither while its peer reads nothing, or once the session is over.
    fn due(&self) -> Option<(Instant, Instant)> {
        /// So many leases as no test case lasts.
        const NEVER: Instant = 100;
        let is_idle = self.room.is_none() && !self.closed;
        let idle = self.idle.as_ref().filter(|_| is_idle)?;
        let lease = match self.fault {
            // The first time it asks, the last message of the establishment had come.
            Fault::AsksEachOwnLease => LEASE * 2,
            Fault::EndsByShorterLease => idle.lease.min(LEASE),
            Fault::EndsLeaseEarly => idle.lease * 3 / 4,
            Fault::OutlivesLease => idle.lease * NEVER,
            _ => idle.lease,
        };
        let kept = match self.fault {
            Fault::KeepsLate => LEASE,
            Fault::KeepsNothing => LEASE * NEVER,
            _ => LEASE / KEEPS_PER_LEASE,
        };
        let ends = match self.fault {
            // The first turn it asks in that begins after the last batch.
            Fault::AsksEachStatedLease => {
                let turns = (idle.heard - idle.since + lease - 1) / lease;
                idle.since + (turns + 1) * lease
            }
            _ => idle.heard + lease,
        };
        Some((ends, idle.spoke + kept))
    }

    /// Ends the link whose lease has passed by `now`, or keeps it where it was idle.
    fn idles(&mut self, now: Instant) {
        match self.due() {
            Some((ends, _)) if ends <= now => self.ends_link(now),
            Some((_, keeps)) if keeps <= now => self.keeps(now),
            _ => {}
        }
    }

    /// Sends what keeps its link.
    fn keeps(&mut self, now: Instant) {
        match self.fault {
            Fault::KeepsNothing => {}
            Fault::KeepsReserved => self.puts(now, &[0x24]),
            // The final Interest of an id nothing has.
            Fault::KeepsByFrames => self.frames(now, &[0x19, 1]),
            _ => self.puts(now, &[0x04]),
        }
    }

    fn puts(&mut self, now: Instant, message: &[u8]) {
        let mut batch = match self.in_datagrams {
            true => Vec::new(),
            false => u16::try_from(message.len()).unwrap().to_le_bytes().to_vec(),
        };
        batch.extend_from_slice(message);
        match &mut self.room {
            Some(room) => {
                *room = room.saturating_sub(1);
                self.line.push(batch);
            }
            None => self.says(self.link, now, batch),
        }
    }

    /// Its peer reads nothing of the link from here on, or reads on.
    fn held(&mut self, held: bool, now: Instant) {
        /// A put of 2000 bytes in batches of 256, and the first Fragments of another.
        const ROOM: usize = 11;
        if held {
            self.room = Some(ROOM);
            return;
        }
        self.room = None;
        for batch in std::mem::take(&mut self.line) {
            self.says(self.link, now, batch);
        }
        if self.fault == Fault::EndsLinkAtCut && self.closed {
            self.says("ac", now, Vec::new());
        }
        if let Some(number) = self.owed.take() {
            self.confirms(now, number, 0);
        }
    }

    /// The upper tester's message of the variant `of`, whose record is the CBOR `record`.
    fn answers(&mut self, now: Instant, of: &str, record: &[&[u8]]) {
        let mut octets = vec![0xa1, 0x00, 0xa1];
        octets.extend(text(of));
        octets.extend(record.concat());
        self.says("ut", now, octets);
    }

    fn confirms(&mut self, now: Instant, number: u16, result: u8) {
        let (of, to) = (text("result"), text("sequence_number"));
        self.answers(
            now,
            "confirm",
            &[&[0xa2], &of, &[result], &to, &uint(number)],
        );
    }

    fn confirms_made(&mut self, now: Instant, number: u16, handle: u8) {
        let (made, of, to) = (text("handle"), text("result"), text("sequence_number"));
        let record: [&[u8]; 7] = [
            &[0xa3],
            &made,
            &uint(handle.into()),
            &of,
            &[0],
            &to,
            &uint(number),
        ];
        self.answers(now, "confirm", &record);
    }

    /// Confirms the command `number` with an entity it makes.
    fn makes(&mut self, now: Instant, number: u16) -> bool {
        if self.fault == Fault::MakesNoEntity {
            self.confirms(now, number, 5);
            return false;
        }
        self.handle += 1;
        self.confirms_made(now, number, self.handle);
        if self.fault == Fault::LosesObservations {
            let (at, count) = (text("at_ns"), text("count"));
            let record: [&[u8]; 5] = [&[0xa2], &at, &[7], &count, &[1]];
            self.answers(now, "observations_lost", &record);
        }
        true
    }

    fn indicates(&mut self, now: Instant, of: &str, record: &[&[u8]]) {
        self.indicated += 1;
        let (most, other) = match self.fault {
            Fault::GivesNone => (0, 0),
            Fault::GivesFirstAlone => (1, 0),
            Fault::GivesTwoAlone => (2, 0),
            Fault::GivesThreeAlone => (3, 0),
            Fault::GivesOtherFirst => (u8::MAX, 1),
            Fault::GivesOtherSecond => (u8::MAX, 2),
            Fault::GivesOtherThird => (u8::MAX, 3),
            Fault::GivesOtherFourth => (u8::MAX, 4),
            _ => (u8::MAX, 0),
        };
        if self.indicated > most {
            return;
        }
        // The end of a get nobody made.
        let end: [&[u8]; 3] = [&[0xa1], &text("get"), &[0x18, 0x63]];
        let (of, record) = match self.indicated == other {
            true => ("REPLY_END", &end[..]),
            false => (of, record),
        };
        let (at, report, of) = (text("at_ns"), text("report"), text(of));
        let head: [&[u8]; 6] = [&[0xa2], &at, &[7], &report, &[0xa1], &of];
        let octets = [&head.concat()[..], &record.concat()].concat();
        self.answers(now, "indication", &[&octets]);
    }

    /// The sequence number of what it sends now of the priority `priority`, as its octets.
    fn number(&mut self, priority: usize) -> Vec<u8> {
        let numbered = match self.fault {
            Fault::NumbersPrioritiesTogether => &mut self.numbered[DATA],
            _ => &mut self.numbered[priority],
        };
        let number = *numbered;
        *numbered = match self.fault {
            Fault::RepeatsNumber => number,
            Fault::NumbersPastLast => number + 1,
            _ => (number + 1) & 0x7f,
        };
        match number {
            0..0x80 => vec![number],
            // Past the largest of 8 bits, as the integer it is.
            _ => vec![number, 1],
        }
    }

    /// Sends `messages` of the priority 5.
    fn frames(&mut self, now: Instant, messages: &[u8]) {
        const DECLARE: u8 = 0x1e;
        const RESPONSE_FINAL: u8 = 0x1a;
        let mut messages = messages.to_vec();
        match (self.fault, messages[0] & 0x1f) {
            (Fault::SetsDeclareBit, DECLARE) | (Fault::SetsFinalBit, RESPONSE_FINAL) => {
                messages[0] |= RESERVED;
            }
            _ => {}
        }
        self.frames_of(DATA, now, &messages);
    }

    /// Sends `messages` in a Frame of the priority `priority`, where the session has them, or in
    /// Fragments where its peer takes no batch that large.
    fn frames_of(&mut self, priority: usize, now: Instant, messages: &[u8]) {
        // Every message of its own while the link takes no more is one it may drop.
        if self.room == Some(0) {
            return;
        }
        let priority = if self.of_priorities { priority } else { DATA };
        let says = priority != DATA && self.fault != Fault::LeavesPriorityUnsaid;
        let said = [SAID, u8::try_from(priority).unwrap()];
        let said: &[u8] = if says { &said } else { &[] };
        let head = 2 + said.len();
        if head + messages.len() <= self.peer_takes || self.fault == Fault::IgnoresSize {
            let number = self.number(priority);
            let header = if says { 0x25 | EXTENDED } else { 0x25 };
            let header = match self.fault {
                Fault::SetsFrameBit => header | RESERVED,
                _ => header,
            };
            return self.puts(now, &[&[header], &number[..], said, messages].concat());
        }
        let marked = head + 1;
        let widest = match self.fault {
            Fault::WidensFragments => self.peer_takes - head + 1,
            _ => self.peer_takes - marked,
        };
        let mut parts: Vec<&[u8]> = messages.chunks(widest).collect();
        if self.fault == Fault::EndsFragmentsEarly {
            parts.pop();
        }
        if self.fault == Fault::DropsWhole && self.room.is_some_and(|room| room < parts.len()) {
            self.room = Some(0);
            return;
        }
        let apart = self.fault == Fault::CountsFragments;
        if apart {
            std::mem::swap(&mut self.numbered, &mut self.cut);
        }
        for (at, part) in parts.iter().enumerate() {
            if self.room == Some(0) {
                return match self.fault {
                    Fault::JoinsCutMessage => {}
                    // A last Fragment of no bytes, which has room of its own.
                    Fault::EndsCutMessage => {
                        let number = self.number(priority);
                        self.puts(now, &[&[0x26], &number[..]].concat());
                    }
                    Fault::EndsLinkAtCut => self.closed = true,
                    // The number of the Fragment that did not leave.
                    _ => drop(self.number(priority)),
                };
            }
            let number = self.number(priority);
            let more = if at + 1 < parts.len() { 0x40 } else { 0 };
            let first = match self.fault {
                Fault::MarksEvery => true,
                Fault::MarksNone => false,
                _ => at == 0,
            };
            // The first marker, which the peer does nothing with where it agreed on no patch.
            let marker: &[u8] = if first { &[0x02] } else { &[] };
            let once = self.fault == Fault::SaysPriorityOnce && at > 0;
            let mut extensions = if once { Vec::new() } else { said.to_vec() };
            if let (Some(header), true) = (extensions.first_mut(), first) {
                *header |= EXTENDED;
            }
            extensions.extend(marker);
            let chained = if extensions.is_empty() { 0 } else { EXTENDED };
            let header = 0x26 | more | chained;
            self.puts(now, &[&[header], &number[..], &extensions, part].concat());
        }
        if apart {
            std::mem::swap(&mut self.numbered, &mut self.cut);
        }
    }

    /// The flags N and M and the wire expression of `key`, which it first declares a part of.
    fn names(&mut self, now: Instant, key: &str) -> (u8, Vec<u8>) {
        let declares = |id: u8, text: &str| [&[0x1e, 0x20, id][..], &of_text(0, text)].concat();
        let narrowed = key.replace(|of: char| !of.is_ascii(), "?");
        let key = match self.fault {
            Fault::NamesOther => "a/c",
            Fault::NarrowsText => &narrowed,
            _ => key,
        };
        let Some((before, _)) = key.split_once('/') else {
            return (0x20, of_text(0, key));
        };
        let before = match self.fault {
            Fault::DeclaresWhole => key,
            _ => before,
        };
        // Whole, too, where nothing may come between two messages, or where a chunk may be empty.
        let whole = [
            Fault::NamesWhole,
            Fault::JoinsCutMessage,
            Fault::EndsCutMessage,
            Fault::WritesIllFormed,
        ];
        if whole.contains(&self.fault) {
            return (0x20, of_text(0, key));
        }
        // One id for one text, whichever key expressions it named before.
        let id = before.as_bytes()[0] & 0x0f;
        let after = &key[before.len()..];
        self.frames(now, &declares(id, before));
        self.named.push((id, before.to_owned()));
        if after.is_empty() {
            return (0x40, vec![id]);
        }
        let scope = match self.fault {
            Fault::NamesUndeclared => 0x10,
            Fault::NamesOneOfSeveral => {
                self.frames(now, &declares(0x11, "other"));
                id
            }
            _ => id,
        };
        (0x60, of_text(scope, after))
    }

    /// The encoding `text`, as a Put carries it.
    fn encoded(&self, text: &str) -> Vec<u8> {
        let (name, schema) = text.split_once(';').unwrap_or((text, ""));
        let id = ENCODINGS.iter().position(|of| *of == name).unwrap();
        let id = u8::try_from(id).unwrap() << 1;
        match (self.fault, schema) {
            (Fault::LeavesEncoding, _) => Vec::new(),
            (Fault::LeavesSchema, _) | (_, "") => vec![id],
            _ => {
                let length = u8::try_from(schema.len()).unwrap();
                [&[id | 1, length], schema.as_bytes()].concat()
            }
        }
    }

    /// What a Put of its user's has before its payload, after the flags of its header that say so:
    /// its encoding and its attachment, each where there is one.
    fn before_payload(&self, encoding: &[u8], attachment: Option<&[u8]>) -> (u8, Vec<u8>) {
        let attachment = attachment.filter(|_| self.fault != Fault::LeavesAttachment);
        let extension = attachment.map_or(Vec::new(), beside);
        let encoded = if encoding.is_empty() { 0 } else { ENCODED };
        let extended = if extension.is_empty() { 0 } else { EXTENDED };
        (encoded | extended, [encoding, &extension].concat())
    }

    /// The Query of a get: its consolidation, its parameters and its body, each where its user gave
    /// one.
    fn query(&self, consolidation: Option<u8>, parameters: &str, body: Option<&[u8]>) -> Vec<u8> {
        let consolidation = consolidation.filter(|_| self.fault != Fault::LeavesConsolidation);
        let parameters = match self.fault {
            Fault::LeavesParameters => "",
            _ => parameters,
        };
        let mut query = vec![0x03];
        if let Some(consolidation) = consolidation {
            query[0] |= 0x20;
            query.push(consolidation);
        }
        if !parameters.is_empty() {
            query[0] |= 0x40;
            query.push(u8::try_from(parameters.len()).unwrap());
            query.extend(parameters.bytes());
        }
        if let Some(body) = body.filter(|_| self.fault != Fault::LeavesBody) {
            // The encoding of the id 0, with no schema.
            let encoding: &[u8] = match self.fault {
                Fault::LeavesBodyEncoding => &[],
                _ => &[0],
            };
            query[0] |= EXTENDED;
            query.extend(beside(&[encoding, body].concat()));
        }
        query
    }

    /// The extensions of the Request of a get: its timeout in milliseconds, where its user gave one.
    fn timed(&self, timeout: Option<u16>) -> Vec<u8> {
        const TIMEOUT: u8 = 0x26;
        let timeout = match self.fault {
            Fault::LeavesTimeout => None,
            Fault::SaysTimeoutInSeconds => timeout.map(|timeout| timeout / 1000),
            _ => timeout,
        };
        let Some(timeout) = timeout else {
            return Vec::new();
        };
        let low = u8::try_from(timeout & 0x7f).unwrap();
        match u8::try_from(timeout >> 7).unwrap() {
            0 => vec![TIMEOUT, low],
            high => vec![TIMEOUT, low | 0x80, high],
        }
    }

    /// The timestamp a command gives, as a body carries it: none where it gives none.
    fn stamped(&self, time: Option<&[u8]>, id: Option<&[u8]>, deletes: bool) -> Vec<u8> {
        let (Some(time), Some(id)) = (time, id) else {
            return Vec::new();
        };
        let (eight, id) = (time[1..9].try_into().unwrap(), read_octets(id));
        assert_eq!(time[0], 0x1b, "a time of eight bytes");
        let time = u64::from_be_bytes(eight);
        let time = match self.fault {
            Fault::StampsNothing => return Vec::new(),
            Fault::StampsOnlyPuts if deletes => return Vec::new(),
            Fault::StampsOwnTime => time + 1,
            _ => time,
        };
        // Eight bytes of seven bits each and a mark that more follow, then one of eight bits.
        let mut octets: Vec<u8> = (0..8).map(|at| (time >> (7 * at)) as u8 | 0x80).collect();
        octets.push((time >> 56) as u8);
        octets.push(u8::try_from(id.len()).unwrap());
        [octets, id].concat()
    }

    /// Sends a Push of `payload` on `key`, with the extensions `extensions` and the timestamp
    /// `stamp`, where there is one.
    fn puts_on(
        &mut self,
        now: Instant,
        key: &str,
        extensions: &[u8],
        // What stands before its payload, and the flags of the Put that say it is there.
        (flags, before): (u8, &[u8]),
        payload: &[u8],
    ) {
        let mut payload = payload.to_vec();
        if self.fault == Fault::SendsOther {
            payload[0] ^= 1;
        }
        let length = length_of(&payload);
        let put = [&[0x01 | flags], before, &length, &payload].concat();
        self.pushes(now, key, extensions, &put);
    }

    /// Sends a Push of the Put or the Del `body` on `key`, with the extensions `extensions`.
    fn pushes(&mut self, now: Instant, key: &str, extensions: &[u8], body: &[u8]) {
        self.given += 1;
        let once = self.fault == Fault::PushesOnce && self.given > 1;
        if self.fault == Fault::SendsNothing || once {
            return;
        }
        let (flags, key) = self.names(now, key);
        let extended = if extensions.is_empty() { 0 } else { 0x80 };
        let head = [0x1d | flags | extended];
        let mut message = [&head, &key[..], extensions, body].concat();
        if self.fault == Fault::SharesBatch {
            let final_interest = [0x19, 1];
            message.extend(final_interest);
        }
        // A message whose quality of service it says goes on the channel of its priority.
        let priority = match extensions {
            [0x21, qos] => usize::from(qos & 0x07),
            _ => DATA,
        };
        self.frames_of(priority, now, &message);
    }

    /// Answers the Request `request` with a Reply of the Put or the Del `body` on `key`.
    fn answers_request(&mut self, now: Instant, request: u8, key: &str, body: &[u8]) {
        const DEL: u8 = 0x02;
        let mut body = [&[0x04], body].concat();
        match self.fault {
            Fault::SetsReplyBit => body[0] |= RESERVED,
            Fault::SetsDelBit if body[1] & 0x1f == DEL => body[1] |= RESERVED,
            _ => {}
        }
        self.responds(now, request, key, &body);
    }

    /// Sends a Response to the Request `request` on `key`, whose body is `body`.
    fn responds(&mut self, now: Instant, request: u8, key: &str, body: &[u8]) {
        let (flags, key) = self.names(now, key);
        let request = match self.fault {
            Fault::AnswersOtherId => request + 2,
            _ => request,
        };
        let head = [0x1b | flags, request];
        let message = [&head[..], &key, body].concat();
        self.frames(now, &message);
        if self.fault == Fault::AnswersTwice {
            self.frames(now, &message);
        }
    }

    /// The octets of the first of the Pushes on a key written whole that `messages` holds.
    fn length_of_push(messages: &[u8]) -> usize {
        let keyed = &messages[3 + usize::from(messages[2])..];
        let body = match messages[0] & EXTENDED {
            0 => keyed,
            _ => past_extensions(keyed),
        };
        let encoded = &body[past_encoding(body)..];
        let rest = match body[0] & EXTENDED {
            0 => encoded,
            _ => past_extensions(encoded),
        };
        let length = messages.len() - rest.len();
        if body[0] & 0x1f == DEL {
            return length;
        }
        let payload = messages[length];
        assert!(payload < 0x80, "a payload of a one-byte length");
        length + 1 + usize::from(payload)
    }

    /// Takes the Frame of two Pushes `messages`, whose batch must have left as two writes, the
    /// first of which ended inside the second Push.
    fn takes_two(&mut self, messages: &[u8], now: Instant) {
        // The batch's length and the Frame's header and number.
        const BEFORE: usize = 4;
        let first = self.first_write.take().expect("a batch in two writes");
        let second = Self::length_of_push(messages);
        assert_eq!(
            second + Self::length_of_push(&messages[second..]),
            messages.len()
        );
        assert!((BEFORE + second + 1..BEFORE + messages.len()).contains(&first));
        let (one, other) = messages.split_at(second);
        match self.fault {
            Fault::TakesFirstWrite => self.takes(one, now),
            Fault::GivesLastFirst => {
                self.takes(other, now);
                self.takes(one, now);
            }
            _ => {
                self.takes(one, now);
                self.takes(other, now);
            }
        }
    }

    /// The length of the payload of the Push `message`, and what the message holds of it.
    fn payload_of(message: &[u8]) -> (usize, &[u8]) {
        let body = &message[3 + usize::from(message[2])..];
        let rest = &body[past_encoding(body)..];
        match rest[0] {
            short @ 0..0x80 => (usize::from(short), &rest[1..]),
            low => (
                usize::from(low & 0x7f) | (usize::from(rest[1]) << 7),
                &rest[2..],
            ),
        }
    }

    /// Takes the bytes `whole` that Fragments carried, where they are a message.
    fn takes_rejoined(&mut self, whole: &[u8], now: Instant) {
        const PUSH: u8 = 0x1d;
        let is_whole = |(length, payload): (usize, &[u8])| length <= payload.len();
        let reads = whole[0] & 0x1f == PUSH && is_whole(Self::payload_of(whole));
        match self.fault {
            Fault::DropsFragments => {}
            Fault::CutsFragments | Fault::JoinsOverGap | Fault::TakesGivenUp => {
                self.takes(whole, now);
            }
            _ if reads => self.takes(whole, now),
            Fault::EndsOverUnread | Fault::IgnoresMarkers => self.closed = true,
            _ => {}
        }
    }

    /// Takes the Fragment of the header `header`, on the channel `channel` of the priority
    /// `priority`, which `follows` the last one there: `carried` is what stands after its sequence
    /// number and the priority it says.
    fn takes_fragment(
        &mut self,
        header: u8,
        carried: &[u8],
        (channel, priority): (usize, usize),
        follows: bool,
        now: Instant,
    ) {
        const MORE: u8 = 0x40;
        const FIRST: u8 = 0x02;
        const DROP: u8 = 0x03;
        let (marker, bytes) = match header & EXTENDED {
            0 => (None, carried),
            _ => (Some(carried[0]), &carried[1..]),
        };
        let heeds = match self.fault {
            Fault::HeedsMarkers => true,
            Fault::IgnoresMarkers => false,
            _ => self.patched,
        };
        let marker = marker.filter(|_| heeds);
        let channel = match self.fault {
            Fault::SharesFragments => 0,
            _ => channel,
        };
        let priority = match self.fault {
            Fault::JoinsPriorities => DATA,
            _ => priority,
        };
        let held = &mut self.fragments[channel][priority];
        let starts = marker == Some(FIRST);
        let judged = !starts || self.fault == Fault::DropsFirstAfterGap;
        if !follows && !held.is_empty() && judged && self.fault != Fault::JoinsOverGap {
            self.broken = true;
            return held.clear();
        }
        if self.broken && self.fault == Fault::RecoversByFrame {
            return;
        }
        match marker {
            None if heeds && held.is_empty() => return,
            None => {}
            Some(FIRST) => held.clear(),
            Some(DROP) => {
                let given_up = std::mem::take(held);
                if self.fault == Fault::TakesGivenUp {
                    self.takes_rejoined(&given_up, now);
                }
                return;
            }
            Some(other) => panic!("{other} is no marker of a Fragment"),
        }
        let ends = header & MORE == 0;
        if ends && held.is_empty() && self.fault == Fault::DropsLoneFragment {
            return;
        }
        if !ends || self.fault != Fault::CutsFragments {
            held.extend_from_slice(bytes);
        }
        if ends {
            let whole = std::mem::take(held);
            self.takes_rejoined(&whole, now);
        }
    }

    /// Whether the sequence number `number` comes after `last`, as it holds.
    fn comes_after(&self, number: u64, last: u64) -> bool {
        let further = number.wrapping_sub(last);
        let on = further & self.largest;
        let half = self.largest / 2 + 1;
        match self.fault {
            Fault::TakesRepeated => true,
            Fault::TakesBehind => on != 0,
            Fault::NeverBeginsAgain => number > last,
            // What it holds for the largest number is the largest of one bit more.
            Fault::CountsEveryBit => {
                (1..=self.largest).contains(&(further & (self.largest << 1 | 1)))
            }
            Fault::TakesHalfOn => (1..=half).contains(&on),
            Fault::TakesQuarterOn => (1..=half / 2).contains(&on),
            _ => (1..half).contains(&on),
        }
    }

    /// The key expression its peer declared under `id`.
    fn declared_under(&self, id: u8) -> Option<&str> {
        let mut declared = self.declared.iter();
        let held = declared.find(|(of, _)| *of == id);
        held.map(|(_, key)| key.as_str())
    }

    /// Indicates the sample of the Push `message` to each subscriber whose key expression matches,
    /// with `attachment` beside its payload and of the quality of service `qos`, where it says one.
    fn takes_push(
        &mut self,
        message: &[u8],
        attachment: Option<&[u8]>,
        qos: Option<u8>,
        now: Instant,
    ) {
        const NAMED: u8 = 0x20;
        const PUT: u8 = 0x01;
        assert!(message[0] & NAMED != 0);
        let (key, body) = message[3..].split_at(usize::from(message[2]));
        let deletes = body[0] == DEL;
        assert!(deletes || body[0] & !ENCODED == PUT);
        let (length, payload) = match deletes {
            true => (0, &[][..]),
            false => Self::payload_of(message),
        };
        let encoding = match self.fault {
            Fault::GivesNoEncoding => String::new(),
            _ => encoding_text(&body[..past_encoding(body)]),
        };
        let key = std::str::from_utf8(key).unwrap();
        let before = match message[1] {
            0 => "",
            scope => match self.declared_under(scope) {
                Some(before) => before,
                None => return,
            },
        };
        let key = &(before.to_string() + key);
        if canon_of(key).is_none() {
            match self.fault {
                Fault::GivesIllFormed => {}
                Fault::EndsOverIllFormed => return self.ends_link(now),
                _ => return,
            }
        }
        let payload = match self.fault {
            Fault::CutsFragments | Fault::JoinsOverGap | Fault::TakesGivenUp => payload,
            _ => &payload[..length],
        };
        let drops = match self.fault {
            Fault::GivesNoSample => true,
            Fault::DropsWideText => !key.is_ascii(),
            _ => false,
        };
        if drops {
            return;
        }
        let count = u16::try_from(payload.len()).unwrap().to_be_bytes();
        let count: &[u8] = match count {
            [0, few @ 0..24] => &[0x40 | few],
            [high, low] => &[0x59, high, low],
        };
        let (keyexpr, of) = (text("keyexpr"), text("payload"));
        let (subscriber, kind) = (text("subscriber"), text("sample_kind"));
        let matching: Vec<u8> = self
            .entities
            .iter()
            .filter(|of| of.kind == SUBSCRIBER && self.matches(&of.key, key))
            .map(|of| of.handle)
            .collect();
        let key = text(key);
        let encoding = match &encoding[..] {
            "" => Vec::new(),
            said => [text("encoding"), text(said)].concat(),
        };
        let attachment = attachment.filter(|_| self.fault != Fault::GivesNoAttachment);
        let attachment =
            attachment.map_or(Vec::new(), |of| [text("attachment"), bytes_of(of)].concat());
        let last = self.told_qos;
        self.told_qos = qos.or(last);
        let qos = match self.fault {
            Fault::TakesLastQos => qos.or(last),
            _ => qos,
        };
        let priority = [
            text("priority"),
            vec![qos.map_or(DATA as u8, |of| of & 0x07)],
        ]
        .concat();
        let fields = 5 + u8::from(!encoding.is_empty()) + u8::from(!attachment.is_empty());
        let given = u8::from(deletes && self.fault != Fault::GivesDeleteAsPut);
        for handle in matching {
            let sample: [&[u8]; 13] = [
                &[0xa0 | fields],
                &keyexpr,
                &key,
                &of,
                count,
                payload,
                &encoding,
                &priority,
                &attachment,
                &subscriber,
                &uint(handle.into()),
                &kind,
                &[given],
            ];
            self.indicates(now, "SAMPLE", &sample);
            if matches!(self.fault, Fault::GivesTwice | Fault::GivesBestEffortTwice) {
                self.indicates(now, "SAMPLE", &sample);
            }
        }
    }

    fn matches(&self, subscribed: &str, key: &str) -> bool {
        if let Some((before, after)) = subscribed.split_once("$*") {
            let Some(rest) = key.strip_prefix(before) else {
                return false;
            };
            return match (self.fault, rest.strip_suffix(after)) {
                (Fault::MatchesAnyEnd, _) => true,
                (_, None) => false,
                (Fault::MatchesAcross, _) => true,
                (Fault::MatchesNotNone, Some("")) => false,
                (_, Some(text)) => !text.contains('/'),
            };
        }
        let Some((before, after)) = subscribed.split_once("**") else {
            return subscribed == key;
        };
        let rest = key.strip_prefix(before);
        match self.fault {
            Fault::MatchesAnyEnd => rest.is_some(),
            Fault::MatchesNotNone => rest.is_some_and(|rest| rest.ends_with(after)),
            _ => rest.is_some_and(|rest| rest.ends_with(after) || rest == &after[1..]),
        }
    }

    fn told(&mut self, octets: &[u8], now: Instant) {
        let after = |of: &str| {
            let at = octets
                .windows(of.len())
                .position(|at| at == of.as_bytes())?;
            Some(&octets[at + of.len()..])
        };
        let holds = |of: &str| after(of).is_some();
        let number = after("sequence_number").map_or(0, |rest| match rest[0] {
            0x18 => u16::from(rest[1]),
            0x19 => u16::from_be_bytes([rest[1], rest[2]]),
            short => u16::from(short),
        });
        if self.fault == Fault::NoUpperTester {
            return;
        }
        if holds("hello") {
            let (version, name) = (text("tmp_version"), text("implementation"));
            let record: [&[u8]; 5] = [&[0xa2], &version, &[5], &name, &text("made")];
            self.answers(now, "hello_reply", &record);
        } else if holds("listen_on") {
            const ROUTER: u8 = 2;
            self.listens = true;
            self.is_router = after("session_mode").unwrap()[0] == ROUTER;
            self.handle = 1;
            self.confirms_made(now, number, 1);
        } else if holds("SESSION_OPEN") {
            let version = if self.fault == Fault::OtherVersion {
                8
            } else {
                9
            };
            // The role is a client's, 2, and the zenoh id of four bytes.
            let info = if self.fault == Fault::DialsAsPeer {
                0x31
            } else {
                0x32
            };
            let mut sizes = SIZES;
            if self.fault == Fault::OtherSizes {
                sizes[2] = 0x04;
            }
            // It offers channels of priorities.
            let (header, offer): (u8, &[u8]) = match self.fault {
                Fault::OffersNoPriorities => (0x41, &[]),
                Fault::OffersMandatory => (0xc1, &[0x11]),
                _ => (0xc1, &[0x01]),
            };
            if self.fault != Fault::Silent {
                let init = [&[header, version, info], &ZID[..], &sizes, offer];
                self.puts(now, &init.concat());
            }
        } else if holds("SUBSCRIBER_DECLARE") {
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            self.declares(now, number, (SUBSCRIBER, false), keyexpr);
        } else if holds("QUERYABLE_DECLARE") {
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            let complete = after("complete").is_some_and(|of| of[0] == TRUE);
            let complete = match self.fault {
                Fault::LeavesComplete => false,
                Fault::SaysEveryComplete => true,
                _ => complete,
            };
            self.declares(now, number, (QUERYABLE, complete), keyexpr);
        } else if holds("TOKEN_DECLARE") {
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            self.declares(now, number, (TOKEN, false), keyexpr);
        } else if holds("KEYEXPR_DECLARE") {
            self.makes(now, number);
        } else if holds("SUBSCRIBER_UNDECLARE") {
            self.undeclares(after("subscriber").unwrap()[0], now);
            self.confirms(now, number, 0);
        } else if holds("QUERYABLE_UNDECLARE") {
            let queryable = after("queryable").unwrap()[0];
            self.undeclares(queryable, now);
            self.leaves_queries(queryable, now);
            self.confirms(now, number, 0);
        } else if holds("TOKEN_UNDECLARE") {
            self.undeclares(after("token").unwrap()[0], now);
            self.confirms(now, number, 0);
        } else if holds("PUBLISHER_DECLARE") {
            if self.makes(now, number) {
                // Its Interest, current and future, in the subscribers on the key expression.
                self.frames(now, &[0x79, 1, 0x32, 0, 3, b'a', b'/', b'b']);
            }
        } else if holds("SESSION_PUT") {
            if self.fault == Fault::EndsLinkAtCut && self.closed {
                return self.confirms(now, number, 5);
            }
            if self.fault == Fault::WaitsForRoom && self.room == Some(0) {
                self.owed = Some(number);
                return;
            }
            // Told once it is seen how much of the put left.
            let refuses = matches!(self.fault, Fault::EndsLinkAtCut | Fault::RefusesCutMessage);
            let told_after = refuses && self.room.is_some();
            if !told_after {
                self.confirms(now, number, 0);
            }
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            let payload = after("payload").map(read_octets).unwrap();
            // Its quality of service, where the command gives a priority: that, and whether it
            // blocks.
            let ranked = after("priority").is_some_and(|of| of[0] != DATA as u8);
            let blocks = self.fault == Fault::BlocksDropped
                || self.fault == Fault::BlocksRanked && ranked
                || after("congestion").is_some_and(|congestion| congestion[0] == BLOCK);
            let qos = after("priority").map(|priority| u8::from(blocks) << 3 | priority[0]);
            let qos = qos.filter(|of| *of != DATA as u8 || self.fault == Fault::SaysDefaultQos);
            let qos = qos.map(|of| [0x21, of]);
            let qos: &[u8] = qos.as_ref().map_or(&[], |qos| qos);
            let staged = match self.fault {
                Fault::ClosesFirst | Fault::LosesLastPut => self.staged.replace((keyexpr, payload)),
                _ => Some((keyexpr, payload)),
            };
            let encoding = after("encoding").map(read_text);
            let encoding = encoding.map_or(Vec::new(), |of| self.encoded(&of));
            let attachment = after("attachment").map(read_octets);
            if let Some((keyexpr, payload)) = staged {
                let (flags, before) = self.before_payload(&encoding, attachment.as_deref());
                self.puts_on(now, &keyexpr, qos, (flags, &before), &payload);
            }
            if told_after {
                let failed = if self.room == Some(0) { 5 } else { 0 };
                self.confirms(now, number, failed);
            }
        } else if holds("SESSION_CLOSE") {
            self.idle = None;
            if !matches!(self.fault, Fault::ClosesUnsaid | Fault::SendsNothing) {
                let reason = u8::from(self.fault == Fault::ClosesOtherReason);
                self.puts(now, &[0x23, reason]);
            }
            if self.fault == Fault::SpeaksClosed {
                self.puts(now, &[0x04]);
            }
            self.confirms(now, number, 0);
            if let (Fault::ClosesFirst, Some((keyexpr, payload))) = (self.fault, self.staged.take())
            {
                self.puts_on(now, &keyexpr, &[], (0, &[]), &payload);
            }
        } else if holds("PUBLISHER_PUT") {
            self.confirms(now, number, 0);
            let payload = after("payload").map(read_octets).unwrap();
            let qos: &[u8] = match self.fault {
                Fault::StatesNoQos | Fault::SharesBatch => &[],
                Fault::StatesOtherQos => &[0x21, 0x1d],
                _ => &[0x21, 0x1a],
            };
            let stamp = self.stamped(after("timestamp_time"), after("timestamp_id"), false);
            let stamps = if stamp.is_empty() { 0 } else { 0x20 };
            self.puts_on(now, "a/b", qos, (stamps, &stamp), &payload);
        } else if holds("PUBLISHER_DELETE") {
            self.confirms(now, number, 0);
            let stamp = self.stamped(after("timestamp_time"), after("timestamp_id"), true);
            let head = if stamp.is_empty() { 0x02 } else { 0x22 };
            self.pushes(now, "a/b", &[], &[&[head], &stamp[..]].concat());
        } else if holds("SESSION_ZID") {
            let (said, of, to) = (text("answer"), text("result"), text("sequence_number"));
            let record: [&[u8]; 8] = [&[0xa3], &said, &[0x44], &ZID, &of, &[0], &to, &uint(number)];
            self.answers(now, "confirm", &record);
        } else if holds("TIMESTAMP_NEW") {
            let (of, to) = (text("result"), text("sequence_number"));
            let (id, time) = (text("timestamp_id"), text("timestamp_time"));
            let made = STAMP_TIME.to_be_bytes();
            let record: [&[u8]; 11] = [
                &[0xa4],
                &of,
                &[0],
                &id,
                &[0x44],
                &ZID,
                &time,
                &[0x1b],
                &made,
                &to,
                &uint(number),
            ];
            self.answers(now, "confirm", &record);
        } else if holds("QUERY_REPLY") {
            let Some(request) = self.request_of(after("query").unwrap()[0]) else {
                return self.confirms(now, number, 5);
            };
            self.confirms(now, number, 0);
            let mut payload = after("payload").map(read_octets).unwrap();
            if let (Fault::SendsOther, Some(first)) = (self.fault, payload.first_mut()) {
                *first ^= 1;
            }
            if self.fault == Fault::EndsFirst {
                self.frames(now, &[0x1a, request]);
            }
            if after("is_error").is_some_and(|of| of[0] == TRUE) {
                let header = match self.fault {
                    Fault::SetsErrBit => 0x25,
                    _ => 0x05,
                };
                let length = written_number(payload.len());
                let body = [&[header], &length[..], &payload].concat();
                let answers = self.queries.iter().find(|of| of.request == request);
                let queryable = answers.map(|of| of.queryable).unwrap();
                let on = self.entities.iter().find(|of| of.handle == queryable);
                let on = on.map(|of| of.key.clone()).unwrap();
                if self.fault != Fault::SendsNothing {
                    self.responds(now, request, &on, &body);
                }
                return;
            }
            let keyexpr = after("keyexpr").map(read_text).unwrap();
            let body = if holds("sample_kind") {
                let attachment = after("attachment").map(read_octets).unwrap();
                let length = u8::try_from(attachment.len()).unwrap();
                match self.fault {
                    Fault::LeavesAttachment => vec![0x02],
                    Fault::AnswersDeleteAsPut => vec![0x01, 0],
                    _ => [&[0x82, 0x42, length], &attachment[..]].concat(),
                }
            } else {
                let attachment = after("attachment").map(read_octets);
                let (flags, before) = self.before_payload(&[], attachment.as_deref());
                [
                    &[0x01 | flags],
                    &before[..],
                    &written_number(payload.len()),
                    &payload,
                ]
                .concat()
            };
            let dropped = self.fault == Fault::DropsLongReply && payload.len() > 1024;
            if self.fault != Fault::SendsNothing && !dropped {
                self.answers_request(now, request, &keyexpr, &body);
            }
        } else if holds("QUERY_END") {
            let query = after("query").unwrap()[0];
            let Some(request) = self.request_of(query) else {
                return self.confirms(now, number, 5);
            };
            self.confirms(now, number, 0);
            self.ends_query(now, query, request);
        } else if holds("GET") {
            let selector = after("selector").map(read_text).unwrap();
            if self.makes(now, number) && self.fault != Fault::SendsNothing {
                let (key, parameters) = selector.split_once('?').unwrap_or((&selector, ""));
                let consolidation = after("consolidation").map(|of| of[0]);
                let body = after("payload").map(read_octets);
                let timeout = after("query_timeout").map(|of| {
                    assert_eq!(of[0], 0x19, "a timeout of two bytes");
                    u16::from_be_bytes([of[1], of[2]])
                });
                // Ids of two bytes, from 300 on.
                let after = match self.fault {
                    Fault::RepeatsRequestId => 0,
                    _ => u8::try_from(self.gets.len()).unwrap(),
                };
                let id = 0xac + after;
                self.gets.push(Get {
                    handle: self.handle,
                    id,
                    owed: self.links.clone(),
                });
                let query = self.query(consolidation, parameters, body.as_deref());
                let timed = self.timed(timeout);
                let extended = if timed.is_empty() { 0 } else { EXTENDED };
                let waiting = self.gets.iter().filter(|get| !get.owed.is_empty()).count();
                if self.fault == Fault::HoldsFewGets && waiting > 16 {
                    return;
                }
                for link in self.links.clone() {
                    self.link = link;
                    let (flags, key) = self.names(now, key);
                    let head = [0x1c | extended | flags, id, 0x02];
                    self.frames(now, &[&head[..], &key, &timed, &query].concat());
                }
            }
        } else if holds("reset") {
            self.confirms(now, number, 0);
        }
    }

    /// What it writes for the key expression its user gave, or none where it refuses it.
    fn written(&self, given: String) -> Option<String> {
        match (self.fault, canon_of(&given)) {
            (Fault::WritesIllFormed, None) | (Fault::WritesUncanon, Some(_)) => Some(given),
            (Fault::Canonizes, canon) => canon,
            (_, canon) => canon.filter(|canon| *canon == given),
        }
    }

    /// Declares an entity on `keyexpr`, which the command `number` asked for.
    fn declares(&mut self, now: Instant, number: u16, declared: Declared, keyexpr: String) {
        const INVALID_ARGUMENT: u8 = 2;
        let Some(keyexpr) = self.written(keyexpr) else {
            return self.confirms(now, number, INVALID_ARGUMENT);
        };
        let (kind, complete) = declared;
        let made = self.makes(now, number);
        let id = match self.fault {
            Fault::RepeatsId => 1,
            _ => u8::try_from(self.entities.len()).unwrap() + 1,
        };
        let interest = self.interested(kind, &keyexpr);
        let asked = !self.listens || interest.is_some();
        let full = self.fault == Fault::HoldsFewTokens && self.entities.len() >= 8;
        let left = self.fault == Fault::DeclaresFirstAlone && !self.entities.is_empty();
        let told = (asked || self.established && self.tells_unasked_too())
            && made
            && !(full && kind == TOKEN)
            && !left
            && self.fault != Fault::SendsNothing;
        match interest {
            Some(interest) if self.fault == Fault::TellsLaterUnderId => {
                self.tells_under(now, interest, declared, id, &keyexpr);
            }
            _ if told => self.tells(now, declared, id, &keyexpr),
            _ => {}
        }
        if told && self.fault == Fault::DeclaresTwice {
            self.tells(now, declared, id + 0x10, &keyexpr);
        }
        self.entities.push(Entity {
            handle: self.handle,
            kind,
            complete,
            id,
            key: keyexpr,
            told,
        });
    }

    /// Sends the declaration of an entity.
    fn tells(&mut self, now: Instant, declared: Declared, id: u8, keyexpr: &str) {
        let declaration = self.declaration(now, declared, id, keyexpr);
        let declare: &[u8] = match self.fault {
            Fault::SaysDefaultQos => &[0x1e | EXTENDED, 0x21, DATA as u8],
            _ => &[0x1e],
        };
        self.frames(now, &[declare, &declaration[..]].concat());
    }

    /// Sends the declaration of an entity under the id of the Interest `interest`.
    fn tells_under(
        &mut self,
        now: Instant,
        interest: u8,
        declared: Declared,
        id: u8,
        keyexpr: &str,
    ) {
        let declaration = self.declaration(now, declared, id, keyexpr);
        self.frames(now, &[&[0x3e, interest], &declaration[..]].concat());
    }

    /// The declaration of an entity, with the queryable info where it is complete.
    fn declaration(&mut self, now: Instant, of: Declared, id: u8, keyexpr: &str) -> Vec<u8> {
        let (flags, key) = match self.fault {
            Fault::NamesAtUse => (0x20, of_text(0, keyexpr)),
            _ => self.names(now, keyexpr),
        };
        let (extended, info): (u8, &[u8]) = match of {
            (_, true) => (EXTENDED, &[0x21, 1]),
            _ => (0, &[]),
        };
        [&[of.0 | flags | extended, id], &key[..], info].concat()
    }

    /// The id of the Interest of its peer's that asks for what follows of the kind `kind` on
    /// `keyexpr`.
    fn interested(&self, kind: u8, keyexpr: &str) -> Option<u8> {
        let mut interests = self.interests.iter();
        let of = interests.find(|(_, of, before)| *of == kind && keyexpr.starts_with(before))?;
        Some(of.0)
    }

    /// Whether it tells a peer that opened its session what it declared without being asked.
    fn tells_unasked_too(&self) -> bool {
        matches!(self.fault, Fault::DeclaresUnasked | Fault::DeclaresTwice)
    }

    /// Tells the peer that opened its session what it declared before.
    fn tells_unasked(&mut self, now: Instant) {
        if !self.tells_unasked_too() {
            return;
        }
        let entities = self.entities.iter();
        let told: Vec<_> = entities
            .map(|of| ((of.kind, of.complete), of.id, of.key.clone()))
            .collect();
        for entity in &mut self.entities {
            entity.told = true;
        }
        for (declared, id, key) in told {
            self.tells(now, declared, id, &key);
            if self.fault == Fault::DeclaresTwice {
                self.tells(now, declared, id + 0x10, &key);
            }
        }
    }

    /// Undeclares the entity of the handle `handle`.
    fn undeclares(&mut self, handle: u8, now: Instant) {
        let its = |of: &Entity| of.handle == handle;
        let at = self.entities.iter().position(its).expect("an entity");
        let other = self.entities.iter().find(|of| !its(of));
        let (its_id, its_key) = (self.entities[at].id, &self.entities[at].key);
        let (id, key) = match (self.fault, other) {
            (Fault::UndeclaresOther, Some(other)) => (other.id, its_key),
            (Fault::UndeclaresOtherKey, Some(other)) => (its_id, &other.key),
            _ => (its_id, its_key),
        };
        let undoes = self.entities[at].kind + 1;
        let told = self.entities[at].told;
        // The wire expression extension, whose body is the flag N, no scope and the text.
        let length = u8::try_from(key.len()).unwrap() + 2;
        let keyed = [
            &[0x1e, 0x80 | undoes, id, 0x5f, length, 0x01, 0],
            key.as_bytes(),
        ]
        .concat();
        let ids: Vec<u8> = self.entities.iter().map(|of| of.id).collect();
        if self.fault != Fault::KeepsUndeclared {
            self.entities.remove(at);
        }
        match self.fault {
            Fault::UndeclaresUntold => self.frames(now, &[0x1e, undoes, id]),
            // A peer that did not ask was told of nothing.
            _ if !told => {}
            Fault::UndeclaresUnsaid => {}
            Fault::UndeclaresUnderId => self.frames(now, &[0x3e, 9, undoes, id]),
            Fault::UndeclaresById => self.frames(now, &[0x1e, undoes, id]),
            Fault::DeclaresTwice => {
                for id in [id, id + 0x10] {
                    self.frames(now, &[0x1e, undoes, id]);
                }
            }
            // The flag M, no scope and no text.
            Fault::UndeclaresEmptyKey => {
                self.frames(now, &[0x1e, 0x80 | undoes, id, 0x5f, 0x02, 0x02, 0]);
            }
            Fault::UndeclaresAll => {
                for id in ids {
                    self.frames(now, &[0x1e, undoes, id]);
                }
            }
            _ => self.frames(now, &keyed),
        }
    }

    /// Closes the session over a message it does not take.
    fn refuses(&mut self, now: Instant) {
        self.closed = true;
        self.puts(now, &[0x23, 0x02]);
        if self.fault == Fault::EndsGetByError {
            self.ends_gets(now);
        }
    }

    /// Gives each get that has not ended an error, and its end.
    fn ends_gets(&mut self, now: Instant) {
        let open = self.gets.iter_mut().filter(|get| !get.owed.is_empty());
        let handles: Vec<u8> = open
            .map(|get| {
                get.owed.clear();
                get.handle
            })
            .collect();
        for handle in handles {
            let get = [text("get"), uint(handle.into())].concat();
            let payload = [text("payload"), bytes_of(b"Link lost")].concat();
            let is_error = [text("is_error"), vec![0xf5]].concat();
            self.indicates(now, "REPLY", &[&[0xa3], &get, &payload, &is_error]);
            self.indicates(now, "REPLY_END", &[&[0xa1], &get]);
        }
    }

    /// Ends the link to a peer of its own zenoh id.
    fn refuses_itself(&mut self, now: Instant) {
        let reason = match self.fault {
            Fault::RefusesItselfAfterOpen
            | Fault::RefusesItselfAsInvalid
            | Fault::RefusesItselfLateAsInvalid => 0x02,
            _ => 0x07,
        };
        self.closed = true;
        self.puts(now, &[0x23, reason]);
    }

    /// Whether it opens a link with a peer of its own zenoh id before it refuses it.
    fn refuses_itself_late(&self) -> bool {
        matches!(
            self.fault,
            Fault::RefusesItselfLate
                | Fault::RefusesItselfLateAsInvalid
                | Fault::RefusesItselfLateUnsaid
        )
    }

    /// Tells its user that its open failed, once it has closed the link.
    fn fails_open(&mut self, now: Instant) {
        if self.fault != Fault::RefusesUntold {
            self.confirms(now, 1, 5);
        }
    }

    /// Ends the link its peer closed the session of.
    fn ends_link(&mut self, now: Instant) {
        self.closed = true;
        if self.fault == Fault::CrossesClose {
            self.puts(now, &[0x04]);
            self.puts(now, &[0x04]);
        }
        match self.fault {
            Fault::LeavesLink => return,
            Fault::KeepsSession => {
                for _ in 0..3 {
                    self.puts(now, &[0x04]);
                }
                return;
            }
            Fault::EndsUnsaid => {}
            Fault::EndsLeaseOtherwise => self.puts(now, &[0x23, 0x00]),
            // A Close of the reason expired, as zenoh-pico answers one.
            _ => self.puts(now, &[0x23, 0x05]),
        }
        if self.fault == Fault::SpeaksClosed {
            self.puts(now, &[0x04]);
        }
        self.says("ac", now, Vec::new());
    }

    /// Sends the ResponseFinal of the Request `request`.
    fn ends_request(&mut self, now: Instant, request: u8) {
        let ends = match (self.fault, request) {
            (Fault::NeverEnds | Fault::EndsFirst, 5) => 0,
            (Fault::EndsTwice, 5) => 2,
            (Fault::EndsFirstAlone, other) if other != 5 => 0,
            _ => 1,
        };
        if self.fault == Fault::EndsStray {
            self.frames(now, &[0x1a, request + 0x20]);
        }
        for _ in 0..ends {
            self.frames(now, &[0x1a, request]);
        }
    }

    /// The key expression of the Request `message`, whose scope is of what it declared itself, as
    /// the lower tester names none of its own in one. `None` for a scope it declared nothing under.
    fn key_of_request(&self, message: &[u8]) -> Option<String> {
        const NAMED: u8 = 0x20;
        const SENDERS: u8 = 0x40;
        assert_eq!(message[0] & SENDERS, 0, "a scope of the lower tester's");
        let before = match message[2] {
            0 => "",
            _ if self.fault == Fault::LosesNamed => return None,
            id => &self.named.iter().find(|(of, _)| *of == id)?.1,
        };
        let after = match message[0] & NAMED {
            0 => "",
            _ => std::str::from_utf8(&message[4..][..usize::from(message[3])]).unwrap(),
        };
        Some([before, after].concat())
    }

    /// The handles of the queryables a Request on `key` reaches: every one it matches where it is
    /// `to_all`, else the last one where it matches that.
    fn reached(&self, key: &str, to_all: bool) -> Vec<u8> {
        let queryables = self.entities.iter().filter(|of| of.kind == QUERYABLE);
        let to_all = to_all && self.fault != Fault::ReachesOne;
        let behind = if to_all { usize::MAX } else { 1 };
        let mut reached: Vec<u8> = queryables
            .rev()
            .take(behind)
            .filter(|of| self.matches(&of.key, key) || self.fault == Fault::GivesUnmatched)
            .map(|of| of.handle)
            .collect();
        reached.reverse();
        reached
    }

    /// The handle of the get a Response is of whose Request's id starts with the byte `id`.
    fn asked(&self, id: u8) -> Option<u8> {
        let of = self.gets.iter().find(|get| match self.fault {
            Fault::GivesFirstGet => !get.owed.is_empty(),
            Fault::TakesLateReply => get.id == id,
            _ => get.id == id && !get.owed.is_empty(),
        });
        of.map(|get| get.handle)
    }

    /// Takes the Response `message`, whose body is a Reply or an Err.
    fn takes_response(&mut self, message: &[u8], now: Instant) {
        const NAMED: u8 = 0x20;
        const ERR: u8 = 0x05;
        const REPLY: u8 = 0x04;
        const CONSOLIDATED: u8 = 0x20;
        const REPLY_CONSOLIDATED: u8 = REPLY | CONSOLIDATED;
        const PUT: u8 = 0x01;
        assert_eq!(message[2], 0x02, "the id of a Request");
        let Some(handle) = self.asked(message[1]) else {
            return;
        };
        let (key, body) = match message[0] & NAMED {
            0 => (None, &message[4..]),
            _ => {
                let (key, body) = message[5..].split_at(usize::from(message[4]));
                (Some(String::from_utf8(key.to_vec()).unwrap()), body)
            }
        };
        let is_error = body[0] & !ENCODED == ERR;
        let payload = match body {
            _ if is_error => &body[past_encoding(body)..],
            [REPLY_CONSOLIDATED, ..] if self.fault == Fault::DropsConsolidated => return,
            [REPLY, PUT, payload @ ..] | [REPLY_CONSOLIDATED, _, PUT, payload @ ..] => payload,
            other => panic!("{other:?} is no body of a Response"),
        };
        if is_error && self.fault == Fault::DropsErrors {
            return;
        }
        let failed = is_error && self.fault != Fault::GivesErrorAsSample;
        let (length, bytes) = read_number(payload);
        let mut payload = bytes[..usize::try_from(length).unwrap()].to_vec();
        if self.fault == Fault::DropsLongReply && payload.len() > 1024 {
            return;
        }
        if is_error && self.fault == Fault::GivesEncodingToo {
            payload.splice(..0, body[1..past_encoding(body)].iter().copied());
        }
        let mut record = vec![0xa3 + u8::from(key.is_some())];
        record.extend([text("get"), uint(handle.into())].concat());
        if let Some(key) = key {
            record.extend([text("keyexpr"), text(&key)].concat());
        }
        record.extend([text("payload"), bytes_of(&payload)].concat());
        record.extend([text("is_error"), vec![0xf4 + u8::from(failed)]].concat());
        self.indicates(now, "REPLY", &[&record]);
        if self.fault == Fault::GivesTwice {
            self.indicates(now, "REPLY", &[&record]);
        }
    }

    /// Indicates the query of the handle it gave last, on `selector`, to the queryable `queryable`,
    /// with `body` for its payload's field where it has one.
    fn gives_query(&mut self, now: Instant, queryable: u8, selector: &str, body: &[u8]) {
        let fields = 3 + u8::from(!body.is_empty());
        let record: [&[u8]; 8] = [
            &[0xa0 | fields],
            &text("query"),
            &uint(self.handle.into()),
            body,
            &text("selector"),
            &text(selector),
            &text("queryable"),
            &[queryable],
        ];
        self.indicates(now, "QUERY", &record);
    }

    /// The id of the Request of the query `query`, where it holds that one, whose link it sends on
    /// from here on.
    fn request_of(&mut self, query: u8) -> Option<u8> {
        let of = self.queries.iter().find(|of| of.handle == query)?;
        let request = of.request;
        let last = self.queries.iter().rfind(|of| of.request == request);
        self.link = match self.fault {
            Fault::KnowsByRequest => last?.link,
            _ => of.link,
        };
        Some(request)
    }

    /// Ends the query `query` of the Request `request`, and the Request with the last of its queries.
    fn ends_query(&mut self, now: Instant, query: u8, request: u8) {
        let of = self.queries.iter_mut().find(|of| of.handle == query);
        let of = of.expect("a query it holds");
        let link = of.link;
        if std::mem::replace(&mut of.ended, true) {
            return;
        }
        let of_request = || {
            let of_link = self.queries.iter().filter(|of| of.link == link);
            of_link.filter(|of| of.request == request)
        };
        let done = match self.fault {
            Fault::EndsEach => true,
            Fault::EndsAtFirst => of_request().filter(|of| of.ended).count() == 1,
            _ => of_request().all(|of| of.ended),
        };
        if done {
            self.ends_request(now, request);
        }
    }

    /// Goes on with the queries of a queryable that was undeclared, which are its user's to answer.
    fn leaves_queries(&mut self, queryable: u8, now: Instant) {
        match self.fault {
            Fault::ForgetsHeld => self.queries.retain(|of| of.queryable != queryable),
            Fault::EndsAtUndeclare => {
                let of = self.queries.iter().filter(|of| of.queryable == queryable);
                let held: Vec<(u8, u8)> = of.map(|of| (of.handle, of.request)).collect();
                for (query, request) in held {
                    self.ends_query(now, query, request);
                }
            }
            _ => {}
        }
    }

    /// Takes the Interest `message` in the subscribers, the queryables or the tokens on a key
    /// expression that ends in the chunk `**`, and answers it where its mode is current.
    fn answers_interest(&mut self, message: &[u8], now: Instant) {
        const CURRENT: u8 = 0x20;
        const FUTURE: u8 = 0x40;
        const FINAL: u8 = 0x19;
        const SUBSCRIBERS_ON_A_KEY: u8 = 0x32;
        // The key expression follows an id, and M says that its sender declared it.
        const SUBSCRIBERS_UNDER_AN_ID: u8 = 0x72;
        const AGGREGATE: u8 = 0x80;
        const QUERYABLES_ALONE_ON_A_KEY: u8 = 0x34;
        // With the key expressions, whose declarations `names` makes as it needs them.
        const QUERYABLES_ON_A_KEY: u8 = 0x35;
        const TOKENS_ON_A_KEY: u8 = 0x38;
        const EXPRESSIONS_ON_A_KEY: u8 = 0x31;
        if message[0] == FINAL {
            assert_eq!(message.len(), 2, "an id and nothing it asks for");
            if self.fault != Fault::KeepsInterest {
                self.interests.retain(|(id, ..)| *id != message[1]);
            }
            if self.fault == Fault::ForgetsTold {
                for entity in &mut self.entities {
                    entity.told = false;
                }
            }
            return;
        }
        let (current, future) = (message[0] & CURRENT != 0, message[0] & FUTURE != 0);
        assert_eq!(message[0] & !(CURRENT | FUTURE), FINAL);
        let kind = message[2] & !AGGREGATE;
        let named = match message[3] {
            0 => "",
            // An id it knows nothing under restricts the Interest to nothing.
            id => self.declared_under(id).unwrap_or("?"),
        };
        assert_eq!(message[3] != 0, kind == SUBSCRIBERS_UNDER_AN_ID, "whose id");
        let (length, suffix) = (usize::from(message[4]), &message[5..]);
        assert_eq!(suffix.len(), length, "a suffix and nothing after it");
        let suffix = std::str::from_utf8(suffix).unwrap();
        let before = &(named.to_string() + suffix);
        let before = before.strip_suffix("**").expect("what ends in **");
        let aggregate = message[2] & AGGREGATE != 0 && self.fault != Fault::IgnoresAggregate;
        let asked = match kind {
            SUBSCRIBERS_ON_A_KEY | SUBSCRIBERS_UNDER_AN_ID => SUBSCRIBER,
            QUERYABLES_ON_A_KEY | QUERYABLES_ALONE_ON_A_KEY => QUERYABLE,
            TOKENS_ON_A_KEY => TOKEN,
            EXPRESSIONS_ON_A_KEY => EXPRESSION,
            other => panic!("{other} is no kind a case asks for"),
        };
        if self.fault == Fault::SendsNothing
            || self.fault == Fault::TakesBothModes && !(current && future)
        {
            return;
        }
        let holds = self.fault != Fault::HoldsFewInterests || self.interests.len() < 16;
        if future && holds && self.fault != Fault::TellsNothingLater {
            self.interests.push((message[1], asked, before.to_string()));
        }
        if !current {
            return;
        }
        let interest = match self.fault {
            Fault::AnswersOtherId => message[1] + 2,
            _ => message[1],
        };
        let ends = [0x3e, interest, 0x1a];
        if self.fault == Fault::EndsFirst {
            self.frames(now, &ends);
        }
        let every = self.fault == Fault::DeclaresUnmatched;
        let kinds = self.fault == Fault::AnswersEveryKind;
        let entities = self.entities.iter_mut();
        let entities = entities.filter(|of| kinds || of.kind == asked);
        let mut held = Vec::new();
        for entity in entities.filter(|of| every || of.key.starts_with(before)) {
            entity.told |= future;
            held.push((
                (entity.kind, entity.complete),
                entity.id,
                entity.key.clone(),
            ));
        }
        if aggregate {
            // One declaration of the kind asked for, on the key expression of the Interest.
            held.truncate(1);
            for (_, _, key) in &mut held {
                *key = format!("{before}**");
            }
        }
        for (declared, id, key) in held {
            self.tells_under(now, interest, declared, id, &key);
            if self.fault == Fault::AnswersInterestTwice {
                self.tells_under(now, interest, declared, id + 0x10, &key);
            }
        }
        if !matches!(self.fault, Fault::EndsFirst | Fault::NeverEnds) {
            self.frames(now, &ends);
        }
    }

    /// Takes a message of the establishment its peer began, or of the session after it.
    fn accepts(&mut self, message: &[u8], now: Instant) {
        const INIT_SYN: u8 = 0x01;
        const SIZED: u8 = 0x40;
        const IN_SECONDS: u8 = 0x40;
        // What an Init states that leaves S clear.
        const DEFAULTS: [u8; 3] = [0x0a, 0xff, 0xff];
        const OPEN_SYN: u8 = 0x02;
        const FRAME: u8 = 0x25;
        const INTEREST: u8 = 0x19;
        let cookie = match self.fault {
            Fault::GivesHeldCookie => HELD_COOKIE,
            _ => &[7; COOKIE],
        };
        match message[0] {
            of if of & !(EXTENDED | SIZED) == INIT_SYN && self.fault == Fault::Silent => {}
            of if of & !(EXTENDED | SIZED) == INIT_SYN => {
                let (version, of) = (message[1], message[2]);
                if self.fault == Fault::RefusesLink {
                    return self.puts(now, &[0x23, 0x00]);
                }
                if version != 9 && self.fault != Fault::TakesOtherVersion {
                    return self.puts(now, &[0x23, 0x02]);
                }
                if self.fault == Fault::AnswersWithInitSyn {
                    let syn: [&[u8]; 3] = [&[0x41, 9, 0x31], &ZID, &SIZES];
                    return self.puts(now, &syn.concat());
                }
                assert_eq!(of & 0x0c, 0, "no reserved bit");
                let (id, rest) = message[3..].split_at(usize::from(of >> 4) + 1);
                if id.iter().all(|octet| *octet == 0) && self.fault != Fault::TakesZeroId {
                    return;
                }
                self.itself = id == ZID && self.fault != Fault::TakesItself;
                if self.itself && !self.refuses_itself_late() {
                    return self.refuses_itself(now);
                }
                match of & 0x03 {
                    0b01 | 0b10 => {}
                    0b11 if self.fault == Fault::TakesReservedRole => {}
                    0b11 => return,
                    other => panic!("{other} is no role a case opens a session in"),
                }
                let unsaid = message[0] & SIZED == 0;
                let (sizes, extensions) = match rest {
                    extensions if unsaid => (&DEFAULTS[..], extensions),
                    rest => rest.split_at(SIZES.len()),
                };
                let of_pics = unsaid || sizes[1..] == SIZES[1..];
                assert!(of_pics, "the batch size of the PICS");
                assert!(matches!(extensions, [] | [0x27, 1]), "no patch or 1");
                self.peer_takes = usize::from(u16::from_le_bytes([sizes[1], sizes[2]]));
                let least = |of: u8| (sizes[0] & of).min(SIZES[0] & of);
                let stated = match self.fault {
                    Fault::StatesOwnIds => SIZES[0] & 0x0c | least(0x03),
                    Fault::StatesOwnSizes => SIZES[0],
                    Fault::StatesMostUnsized if unsaid => 0x0f,
                    Fault::StatesMostIds if unsaid => 0x0e,
                    _ => least(0x0c) | least(0x03),
                };
                let sizes = [stated, sizes[1], sizes[2]];
                let as_router = self.is_router != (self.fault == Fault::StatesOtherRole);
                let of = if as_router { 0x30 } else { 0x31 };
                let ack: [&[u8]; 5] = [&[0x61, 9, of], &ZID, &sizes, &[COOKIE as u8], cookie];
                self.puts(now, &ack.concat());
            }
            of if of & !IN_SECONDS == OPEN_SYN && self.itself => {
                if self.fault != Fault::RefusesItselfLateUnsaid {
                    self.refuses_itself(now);
                }
            }
            of if of & !IN_SECONDS == OPEN_SYN => {
                let (lease, rest) = self.lease_stated(message);
                assert_eq!(rest[..2], [1, COOKIE as u8]);
                if rest[2..] == cookie[..] || self.fault == Fault::TakesOtherCookie {
                    self.idle = Some(Idle {
                        lease,
                        since: now,
                        heard: now,
                        spoke: now,
                    });
                    self.puts(now, &[0x62, 0x0a, 0x05]);
                    self.established = true;
                    self.tells_unasked(now);
                } else if self.fault == Fault::SpeaksUnopened {
                    self.puts(now, &[0x04]);
                } else if self.fault != Fault::SendsNothing {
                    self.puts(now, &[0x23, 0x02]);
                }
            }
            FRAME => {
                assert!(matches!(message[1], 1..=30), "from the initial number on");
                match message[2] & 0x1f {
                    INTEREST => self.answers_interest(&message[2..], now),
                    _ => self.takes(&message[2..], now),
                }
            }
            other => panic!("{other} is not sent to a node that listens"),
        }
    }

    /// Takes the network messages `message` holds: OAMs, which it leaves, and one that ends it.
    fn takes(&mut self, message: &[u8], now: Instant) {
        const DECLARE: u8 = 0x1e;
        const REQUEST: u8 = 0x1c;
        const RESPONSE: u8 = 0x1b;
        const RESPONSE_FINAL: u8 = 0x1a;
        const INTEREST: u8 = 0x19;
        const OAM: u8 = 0x1f;
        if let Some((extended, after)) = past_final(message) {
            return match self.fault {
                Fault::RefusesOptional if extended => self.refuses(now),
                Fault::EndsFrameAtFinal => {}
                _ => self.takes(after, now),
            };
        }
        if message[0] & 0x1f == OAM {
            return match self.fault {
                Fault::EndsOverOam => self.closed = true,
                Fault::DropsAfterOam => {}
                _ => self.takes(past_oam(message), now),
            };
        }
        if let Some((reader, read)) = misread(message) {
            return match self.fault {
                fault if fault == reader => self.takes(&read, now),
                Fault::SkipsRefused => {}
                _ => self.refuses(now),
            };
        }
        const NODE_ID: u8 = 0x33;
        const TARGET: u8 = 0x34;
        let known: &[u8] = match self.fault {
            Fault::RefusesNodeId => &[TARGET],
            _ => &[NODE_ID, TARGET],
        };
        const MANDATORY: u8 = 0x10;
        let (plain, extensions) = without_extensions(message);
        if extensions
            .iter()
            .any(|header| header & MANDATORY != 0 && !known.contains(header))
        {
            match self.fault {
                Fault::TakesMandatory => {}
                Fault::SkipsRefused => return,
                _ => return self.refuses(now),
            }
        }
        match self.fault {
            _ if plain.len() == message.len() => {}
            Fault::RefusesOptional => return self.refuses(now),
            Fault::DropsExtended => return,
            _ => {}
        }
        let target = target_of(message);
        let held = held_beside(message);
        let qos = qos_of(message, self.fault == Fault::KnowsById);
        let message = &plain[..];
        // The key of a Declare or a Request, whose id is of one byte.
        let key = |at: usize| {
            let (length, rest) = (usize::from(message[at + 1]), &message[at + 2..]);
            let key = String::from_utf8(rest[..length].to_vec()).unwrap();
            (key, &rest[length..])
        };
        match message[0] & 0x1f {
            DECLARE if self.fault == Fault::LosesDeclared => {}
            DECLARE => match message[1] & 0x1f {
                0 if self.fault == Fault::HoldsFewKeys && self.declared.len() == 16 => {}
                0 if self.declared_under(message[2]).is_none() => {
                    self.declared.push((message[2], key(3).0));
                }
                1 if self.fault == Fault::EndsSameKey => {
                    if let Some(ended) = self.declared_under(message[2]).map(str::to_string) {
                        self.declared.retain(|(_, key)| *key != ended);
                    }
                }
                1 if self.fault != Fault::KeepsExpression => {
                    self.declared.retain(|(id, _)| *id != message[2]);
                }
                _ => {}
            },
            REQUEST if self.fault == Fault::GivesNothing => {}
            REQUEST if self.fault == Fault::DropsUntargeted && target.is_none() => {}
            REQUEST if self.fault == Fault::DropsUnnamedMode && asked_of(message).0 > 3 => {}
            REQUEST if self.fault != Fault::TakesAnyTarget && target.is_some_and(|of| of > 2) => {
                if self.fault == Fault::EndsOverTarget {
                    self.ends_link(now);
                }
            }
            REQUEST => {
                let Some(key) = self.key_of_request(message) else {
                    return self.ends_request(now, message[1]);
                };
                let owed = self.queries.iter().filter(|of| !of.ended).count();
                if self.fault == Fault::HoldsFewQueries && owed == 16 {
                    return;
                }
                let reached = self.reached(&key, target == Some(1));
                if reached.is_empty() {
                    if self.fault == Fault::AnswersUnmatched {
                        self.answers_request(now, message[1], &key, b"\x01\x04none");
                    }
                    return self.ends_request(now, message[1]);
                }
                let key = match asked_of(message).1 {
                    "" => key,
                    _ if self.fault == Fault::LeavesParameters => key,
                    parameters => format!("{key}?{parameters}"),
                };
                let body = held.filter(|_| self.fault != Fault::GivesNoBody);
                // What follows the encoding, which has no schema.
                let body = body.map_or(Vec::new(), |body| {
                    [text("payload"), bytes_of(read_number(&body).1)].concat()
                });
                for queryable in reached {
                    self.handle += 1;
                    self.queries.push(Query {
                        handle: self.handle,
                        queryable,
                        request: message[1],
                        link: self.link,
                        ended: false,
                    });
                    self.gives_query(now, queryable, &key, &body);
                }
            }
            RESPONSE if self.fault == Fault::GivesNothing => {}
            RESPONSE => self.takes_response(message, now),
            RESPONSE_FINAL if self.fault == Fault::NeverEnds => {}
            RESPONSE_FINAL => {
                assert_eq!(message[2..], [0x02], "the id of a Request");
                if let Some(handle) = self.asked(message[1]) {
                    let mut gets = self.gets.iter_mut();
                    let get = gets.find(|get| get.handle == handle).unwrap();
                    get.owed.retain(|of| *of != self.link);
                    if self.fault == Fault::EndsGetAtFirst {
                        get.owed.clear();
                    }
                    if get.owed.is_empty() {
                        self.indicates(
                            now,
                            "REPLY_END",
                            &[&[0xa1], &text("get"), &uint(handle.into())],
                        );
                    }
                }
            }
            INTEREST => self.answers_interest(message, now),
            _ => self.takes_push(message, held.as_deref(), qos, now),
        }
    }

    /// The octets of the first transport message of `batch`, which stands before others only where it
    /// is an OAM, a KeepAlive or a Frame of Pushes. One of a Push to refuse is taken to the batch's end.
    fn length_of_message(batch: &[u8]) -> usize {
        const OAM: u8 = 0x00;
        const KEEP_ALIVE: u8 = 0x04;
        const FRAME: u8 = 0x05;
        const PUSH: u8 = 0x1d;
        if batch[0] & 0x1f == OAM {
            return batch.len() - past_oam(batch).len();
        }
        if batch[0] == KEEP_ALIVE {
            return 1;
        }
        if batch[0] & 0x1f != FRAME {
            return batch.len();
        }
        let first = batch.len() - read_number(&batch[1..]).1.len();
        let mut at = first;
        while batch.get(at).is_some_and(|header| header & 0x1f == PUSH) {
            if misread(&batch[at..]).is_some() {
                return batch.len();
            }
            at += Self::length_of_push(&batch[at..]);
        }
        if at == first {
            batch.len()
        } else {
            at
        }
    }

    fn receives_batch(&mut self, batch: &[u8], now: Instant) {
        const KEEP_ALIVE: u8 = 0x04;
        let renews = self.fault != Fault::CountsFromOpen;
        if let Some(idle) = self.idle.as_mut().filter(|_| renews) {
            idle.heard = now;
        }
        let mut rest = batch;
        while !rest.is_empty() {
            let (message, after) = rest.split_at(Self::length_of_message(rest));
            self.receives(message, now);
            let leaves = match self.fault {
                Fault::ReadsFirstMessage => true,
                Fault::LeavesAfterKeepAlive => message[0] == KEEP_ALIVE,
                _ => false,
            };
            if leaves {
                return;
            }
            rest = after;
        }
    }

    /// Takes the Frame or the Fragment `message`, where its sequence number comes after the last one of
    /// its channel and priority.
    fn takes_numbered(&mut self, message: &[u8], now: Instant) {
        const FRAME: u8 = 0x05;
        const FRAGMENT: u8 = 0x06;
        const RELIABLE: u8 = 0x20;
        let of = message[0] & 0x1f;
        let channel = match message[0] & RELIABLE {
            _ if self.fault == Fault::SharesNumbers => 0,
            0 if self.fault == Fault::DropsBestEffort => return,
            0 => 0,
            _ if matches!(
                self.fault,
                Fault::DropsReliable | Fault::GivesBestEffortTwice
            ) =>
            {
                return
            }
            _ => 1,
        };
        let (number, mut carried) = read_number(&message[1..]);
        let mut header = message[0];
        let mut priority = match self.fault {
            Fault::TakesUnsaidApart => 0,
            _ => DATA,
        };
        if header & EXTENDED != 0 && carried[0] & !EXTENDED == SAID {
            let (said, after) = read_number(&carried[1..]);
            if said > 0x07 && self.fault == Fault::RefusesReservedBits {
                return self.refuses(now);
            }
            if self.fault != Fault::SharesPriorities {
                priority = usize::try_from(said & 0x07).unwrap();
            }
            header = header & !EXTENDED | carried[0] & EXTENDED;
            carried = after;
        }
        if priority == 0 && self.fault == Fault::DropsControl {
            return;
        }
        if of == FRAME && header & EXTENDED != 0 {
            if self.fault == Fault::RefusesOptional {
                return self.refuses(now);
            }
            carried = past_extensions(carried);
        }
        let last = std::mem::replace(&mut self.taken[channel][priority], number);
        if !self.comes_after(number, last) {
            self.taken[channel][priority] = last;
            if self.fault == Fault::DropsUnderWay {
                self.fragments[channel][priority].clear();
            }
        } else if of == FRAGMENT {
            let parted = std::mem::take(&mut self.parted[channel][priority]);
            let whole = !parted || self.fault == Fault::JoinsOverFrame;
            let follows = whole && number == (last + 1) & self.largest;
            self.takes_fragment(header, carried, (channel, priority), follows, now);
        } else {
            self.broken = false;
            self.parted[channel][priority] = true;
            match self.first_write {
                Some(_) => self.takes_two(carried, now),
                None => self.takes(carried, now),
            }
        }
    }

    /// The lease that the Open `message` states, and what follows it.
    fn lease_stated<'a>(&self, message: &'a [u8]) -> (Instant, &'a [u8]) {
        const IN_SECONDS: u8 = 0x40;
        let (lease, rest) = read_number(&message[1..]);
        let of_one = match message[0] & IN_SECONDS {
            0 => 1000,
            _ if self.fault == Fault::TakesSecondsForLess => 1000,
            _ => 1_000_000,
        };
        (Instant::try_from(lease).unwrap() * of_one, rest)
    }

    fn receives(&mut self, message: &[u8], now: Instant) {
        if self.listens {
            return self.accepts(message, now);
        }
        const OAM: u8 = 0x00;
        const INIT_ACK: u8 = 0x21;
        const OPEN_ACK: u8 = 0x22;
        const CLOSE: u8 = 0x03;
        const KEEP_ALIVE: u8 = 0x04;
        const FRAME: u8 = 0x05;
        const FRAGMENT: u8 = 0x06;
        match message[0] & 0x1f {
            _ if self.closed => return,
            OAM if self.fault == Fault::EndsOverOam => return self.refuses(now),
            OAM => return,
            CLOSE if message[0] & EXTENDED != 0 && self.fault == Fault::DropsExtended => return,
            CLOSE if self.handle > 0 => {
                const SESSION: u8 = 0x20;
                if message[0] & SESSION == 0 && self.fault == Fault::KeepsLinkAlone {
                    return;
                }
                return self.ends_link(now);
            }
            CLOSE => return self.confirms(now, 1, 5),
            KEEP_ALIVE => {
                match self.fault {
                    Fault::RefusesOptional if message[0] & EXTENDED != 0 => self.refuses(now),
                    // The number of the Frame that follows.
                    Fault::CountsKeepAlive => self.taken = [[1; PRIORITIES]; 2],
                    _ => {}
                }
                return;
            }
            _ if message[0] & 0x3f == OPEN_ACK && self.itself => {
                if self.fault == Fault::RefusesItselfLateUnsaid {
                    return;
                }
                self.refuses_itself(now);
                return self.fails_open(now);
            }
            _ if message[0] & 0x3f == OPEN_ACK && self.fault == Fault::StaysQuietAtAck => return,
            _ if message[0] & 0x3f == OPEN_ACK && self.fault == Fault::EndsOpenAtAck => {
                return self.confirms(now, 1, 5);
            }
            _ if message[0] & 0x3f == OPEN_ACK => {
                self.handle = 1;
                let (lease, rest) = self.lease_stated(message);
                self.idle = Some(Idle {
                    lease,
                    since: now,
                    heard: now,
                    spoke: now,
                });
                // The first number is the one after `taken`.
                let (first, _) = read_number(rest);
                self.taken = [[first.wrapping_sub(1) & self.largest; PRIORITIES]; 2];
                self.parted = [[false; PRIORITIES]; 2];
                self.confirms_made(now, 1, 1);
                if self.fault == Fault::EndsLinkAtOpen {
                    self.closed = true;
                    self.idle = None;
                    return self.says("ac", now, Vec::new());
                }
                return self.keeps(now);
            }
            FRAME | FRAGMENT => return self.takes_numbered(message, now),
            _ => {}
        }
        assert_eq!(message[0] & 0x3f, INIT_ACK);
        match self.fault {
            Fault::StaysQuietAtInit => return,
            Fault::EndsOpenAtInit => return self.confirms(now, 1, 5),
            Fault::OpensUnsaid => return self.confirms_made(now, 1, 1),
            _ => {}
        }
        let zid = 3 + usize::from(message[2] >> 4) + 1;
        let resolution = message[zid];
        let cookie = zid + 4;
        self.peer_takes = usize::from(u16::from_le_bytes([message[zid + 1], message[zid + 2]]));
        self.largest = (1 << [7, 14, 28, 63][usize::from(resolution & 0x03)]) - 1;
        if self.largest == 0x7f {
            self.numbered = [self.begins; PRIORITIES];
            self.cut = self.numbered;
        }
        assert_eq!(usize::from(message[cookie - 1]), COOKIE);
        let extension = message.get(cookie + COOKIE);
        self.patched = extension == Some(&0x27);
        self.of_priorities = extension == Some(&0x01);
        let wider = resolution & 0x03 > SIZES[0] & 0x03 || resolution >> 2 > SIZES[0] >> 2;
        let mandatory = extension.is_some_and(|header| header & 0x10 != 0);
        let of = &message[3..zid];
        self.itself = of == ZID && self.fault != Fault::TakesItself;
        if self.itself && self.fault == Fault::RefusesItselfAfterOpen {
            self.confirms(now, 1, 5);
            return self.refuses_itself(now);
        }
        if self.itself && !self.refuses_itself_late() {
            self.refuses_itself(now);
            return self.fails_open(now);
        }
        let none = of.iter().all(|octet| *octet == 0);
        let reserved = message[2] & 0x0c != 0;
        let refuses = (wider && self.fault != Fault::TakesWider)
            || (reserved && self.fault == Fault::RefusesReservedBits)
            || (none && self.fault != Fault::TakesZeroId)
            || (mandatory && self.fault != Fault::TakesMandatory)
            || (extension.is_some() && self.fault == Fault::RefusesOptional);
        if refuses {
            self.puts(now, &[0x23, 0x02]);
            return self.fails_open(now);
        }
        let mut cookie = message[cookie..cookie + COOKIE].to_vec();
        if self.fault == Fault::OtherCookie {
            cookie[0] ^= 1;
        }
        // 10000 in milliseconds, 10 in seconds, 3 in milliseconds.
        let open: &[u8] = match self.fault {
            Fault::LeaseInSeconds => &[0x42, 0x0a],
            Fault::OtherLease => &[0x02, 0x03],
            _ => &[0x02, 0x90, 0x4e],
        };
        let first: &[u8] = match self.fault {
            Fault::OpensPastLast => &[self.numbered[DATA] | 0x80, 1],
            Fault::OpensPastShort => &[0x80, 0x80, 1],
            _ => &[self.numbered[DATA]],
        };
        self.puts(now, &[open, first, &[COOKIE as u8], &cookie].concat());
        if self.fault == Fault::NumbersFromOther {
            self.numbered = self.numbered.map(|number| number + 1);
        }
    }
}

/// The variable-length integer of at most 63 bits that begins `octets`, and what follows it.
fn read_number(octets: &[u8]) -> (u64, &[u8]) {
    let last = octets.iter().position(|octet| octet & 0x80 == 0).unwrap();
    let (number, rest) = octets.split_at(last + 1);
    let value = number
        .iter()
        .rev()
        .fold(0, |value, octet| value << 7 | u64::from(octet & 0x7f));
    (value, rest)
}

/// `number` as a variable-length integer.
fn written_number(mut number: usize) -> Vec<u8> {
    let mut octets = Vec::new();
    while number >= 0x80 {
        octets.push(u8::try_from(number & 0x7f).unwrap() | 0x80);
        number >>= 7;
    }
    octets.push(u8::try_from(number).unwrap());
    octets
}

/// `number` as an unsigned integer in CBOR.
fn uint(number: u16) -> Vec<u8> {
    match number.to_be_bytes() {
        [0, few @ 0..24] => vec![few],
        [0, number] => vec![0x18, number],
        [high, low] => vec![0x19, high, low],
    }
}

/// What follows the extension that begins `octets`.
fn past_extension(octets: &[u8]) -> &[u8] {
    past_body(octets[0], &octets[1..])
}

/// What follows the OAM, of the transport or of the network, that begins `octets`.
fn past_oam(octets: &[u8]) -> &[u8] {
    let (_, after) = read_number(&octets[1..]);
    let body = match octets[0] & EXTENDED {
        0 => after,
        _ => past_extensions(after),
    };
    past_body(octets[0], body)
}

/// What follows the body that begins `body`, whose encoding `header` says.
fn past_body(header: u8, body: &[u8]) -> &[u8] {
    match header >> 5 & 0x03 {
        0b00 => body,
        0b01 => read_number(body).1,
        0b10 => {
            let (length, bytes) = read_number(body);
            &bytes[usize::try_from(length).unwrap()..]
        }
        _ => panic!("{header} is of the reserved encoding"),
    }
}

/// What follows the chain of extensions that begins `octets`.
fn past_extensions(octets: &[u8]) -> &[u8] {
    let rest = past_extension(octets);
    match octets[0] & EXTENDED {
        0 => rest,
        _ => past_extensions(rest),
    }
}

/// The wire expression of the scope `scope` and the suffix `text`.
fn of_text(scope: u8, text: &str) -> Vec<u8> {
    let length = u8::try_from(text.len()).unwrap();
    [&[scope, length], text.as_bytes()].concat()
}

/// The extension of the header `BESIDE`, the last of its chain, that holds `bytes`.
fn beside(bytes: &[u8]) -> Vec<u8> {
    [&[BESIDE], &length_of(bytes)[..], bytes].concat()
}

/// The length before `bytes`, a variable-length integer of at most two bytes.
fn length_of(bytes: &[u8]) -> Vec<u8> {
    let low = u8::try_from(bytes.len() & 0x7f).unwrap();
    match u8::try_from(bytes.len() >> 7).unwrap() {
        0 => vec![low],
        high => {
            assert!(high < 0x80, "a length of two bytes");
            vec![low | 0x80, high]
        }
    }
}

/// What the attachment or the body beside the Put or the Del a Push has, or the Query a Request has,
/// holds: the extension of the header `BESIDE`, or that of a Del, which is of another id. None where
/// there is no such extension, or where `message` is
/// another.
fn held_beside(message: &[u8]) -> Option<Vec<u8>> {
    const REQUEST: u8 = 0x1c;
    const PUSH: u8 = 0x1d;
    const PUT: u8 = 0x01;
    let mut of = Plain::of(message);
    match message[0] & 0x1f {
        PUSH => of.takes(of.past_key(1)),
        REQUEST => of.takes(of.past_key(of.past_number())),
        _ => return None,
    }
    let body = of.rest;
    if body[0] & EXTENDED == 0 {
        return None;
    }
    // No case sends a Query that has extensions after its consolidation or its parameters.
    let before = if body[0] & 0x1f == PUT {
        past_encoding(body)
    } else {
        1
    };
    const BESIDE_DEL: u8 = 0x42;
    let beside = match body[0] & 0x1f {
        DEL => BESIDE_DEL,
        _ => BESIDE,
    };
    let mut extensions = &body[before..];
    while extensions[0] & !EXTENDED != beside {
        if extensions[0] & EXTENDED == 0 {
            return None;
        }
        extensions = past_extension(extensions);
    }
    let (length, bytes) = read_number(&extensions[1..]);
    Some(bytes[..usize::try_from(length).unwrap()].to_vec())
}

/// A network message read to be given without its extensions.
struct Plain<'a> {
    /// What it has of the message, with no extension.
    plain: Vec<u8>,
    /// What it has not read of it.
    rest: &'a [u8],
    /// The headers of the extensions it left out, each without the flag that another follows.
    extensions: Vec<u8>,
}

impl<'a> Plain<'a> {
    fn of(message: &'a [u8]) -> Self {
        Plain {
            plain: Vec::new(),
            rest: message,
            extensions: Vec::new(),
        }
    }

    /// Takes a header and the `before - 1` octets that stand before its extensions.
    fn takes(&mut self, before: usize) {
        let (taken, rest) = self.rest.split_at(before);
        self.plain.push(taken[0] & !EXTENDED);
        self.plain.extend(&taken[1..]);
        self.rest = rest;
        let mut goes_on = taken[0] & EXTENDED != 0;
        while goes_on {
            let header = self.rest[0];
            self.extensions.push(header & !EXTENDED);
            self.rest = past_extension(self.rest);
            goes_on = header & EXTENDED != 0;
        }
    }

    /// Where the key at `at` ends: a scope of one byte, and a suffix of a one-byte length where N
    /// is set.
    fn past_key(&self, at: usize) -> usize {
        const NAMED: u8 = 0x20;
        match self.rest[0] & NAMED {
            0 => at + 1,
            _ => at + 2 + usize::from(self.rest[at + 1]),
        }
    }

    /// Where the number after the header ends.
    fn past_number(&self) -> usize {
        self.rest.len() - read_number(&self.rest[1..]).1.len()
    }
}

/// The octets of the Put or the Err `body` up to the end of its encoding: its header, and the
/// encoding if it has one.
fn past_encoding(body: &[u8]) -> usize {
    const SCHEMED: u8 = 0x01;
    match body[0] & ENCODED {
        0 => 1,
        _ if body[1] & SCHEMED == 0 => 2,
        _ => 3 + usize::from(body[2]),
    }
}

/// Whether the final declaration that begins `messages` has an extension, and what follows it.
/// `None` where another message begins them.
fn past_final(messages: &[u8]) -> Option<(bool, &[u8])> {
    const DECLARE_TO: u8 = 0x3e;
    const FINAL: u8 = 0x1a;
    let [DECLARE_TO, _, of, after @ ..] = messages else {
        return None;
    };
    match (of & !EXTENDED == FINAL, of & EXTENDED != 0) {
        (false, _) => None,
        (true, false) => Some((false, after)),
        (true, true) => Some((true, past_extensions(after))),
    }
}

/// What reads the Push `message` where the base says that it is to be refused for what no codec
/// writes: the fault of one that takes it, and the Push it takes it for.
fn misread(message: &[u8]) -> Option<(Fault, Vec<u8>)> {
    const PUSH: u8 = 0x1d;
    const PUT: u8 = 0x01;
    const ENCODING: u8 = 0x60;
    const BYTES: u8 = 0x40;
    if message[0] & (EXTENDED | 0x1f) != PUSH {
        return None;
    }
    let (head, body) = message.split_at(Plain::of(message).past_key(1));
    let past_bound = |octets: &[u8]| {
        let (length, _) = read_number(octets);
        (length > u32::MAX.into()).then_some(length as u32)
    };
    let as_put = |rest: &[u8]| [head, &[PUT], rest].concat();
    match body[0] {
        PUT => {
            let length = u8::try_from(past_bound(&body[1..])?).unwrap();
            let (_, payload) = read_number(&body[1..]);
            Some((Fault::CutsLengths, as_put(&[&[length], payload].concat())))
        }
        of if of & !(EXTENDED | ENCODED) == PUT => {
            let is_extended = of & EXTENDED != 0;
            let extension = is_extended.then(|| &body[past_encoding(body)..])?;
            match extension[0] & ENCODING {
                ENCODING => Some((Fault::ReadsReservedEncoding, as_put(&extension[1..]))),
                BYTES => {
                    let length = past_bound(&extension[1..])? as usize;
                    let (_, held) = read_number(&extension[1..]);
                    Some((Fault::CutsLengths, as_put(&held[length..])))
                }
                _ => None,
            }
        }
        of if of & 0x1f == DEL => None,
        _ => Some((Fault::ReadsAnyBody, as_put(&body[1..]))),
    }
}

/// The text of the encoding in `before`, what a Put has before its payload. Empty when it has none.
fn encoding_text(before: &[u8]) -> String {
    let [_, id, rest @ ..] = before else {
        return String::new();
    };
    let name = ENCODINGS[usize::from(id >> 1)];
    match rest {
        [] => name.to_string(),
        [_, schema @ ..] => format!("{name};{}", std::str::from_utf8(schema).unwrap()),
    }
}

/// The consolidation of the Query in the Request `message`, 0 when it says none, and its parameters,
/// empty when it says none.
fn asked_of(message: &[u8]) -> (u8, &str) {
    const CONSOLIDATED: u8 = 0x20;
    const PARAMETERED: u8 = 0x40;
    let of = Plain::of(message);
    let body = &message[of.past_key(of.past_number())..];
    let (consolidation, rest) = match body[0] & CONSOLIDATED {
        0 => (0, &body[1..]),
        _ => (body[1], &body[2..]),
    };
    let parameters = match body[0] & PARAMETERED {
        0 => "",
        _ => std::str::from_utf8(&rest[1..][..usize::from(rest[0])]).unwrap(),
    };
    (consolidation, parameters)
}

/// The target a Request says, when `message` is one and has no extension before that of the target.
fn target_of(message: &[u8]) -> Option<u8> {
    const REQUEST: u8 = 0x1c;
    const TARGET: u8 = 0x34;
    if message[0] & (EXTENDED | 0x1f) != EXTENDED | REQUEST {
        return None;
    }
    let of = Plain::of(message);
    let extensions = &message[of.past_key(of.past_number())..];
    (extensions[0] & !EXTENDED == TARGET).then(|| extensions[1])
}

/// The canon form of the key expression `text` is, or none where it is no key expression.
fn canon_of(text: &str) -> Option<String> {
    let mut chunks: Vec<String> = Vec::new();
    for chunk in text.split('/') {
        let of_wildcards = chunk.replace("$*", "");
        if chunk.is_empty() || of_wildcards.contains(['#', '?', '$']) {
            return None;
        }
        let mut chunk = chunk.to_string();
        while chunk.contains("$*$*") {
            chunk = chunk.replace("$*$*", "$*");
        }
        if chunk == "$*" {
            chunk = "*".to_string();
        }
        let after_any = chunks.last().is_some_and(|last| last == "**");
        match &chunk[..] {
            "**" if after_any => {}
            "*" if after_any => chunks.insert(chunks.len() - 1, chunk),
            _ => chunks.push(chunk),
        }
    }
    Some(chunks.join("/"))
}

/// The value of the QoS extension of the Push `message`, where it begins with one, which `by_id`
/// takes one of its id alone for.
fn qos_of(message: &[u8], by_id: bool) -> Option<u8> {
    const PUSH: u8 = 0x1d;
    const QOS: u8 = 0x21;
    const ID: u8 = 0x0f;
    if message[0] & (EXTENDED | 0x1f) != EXTENDED | PUSH {
        return None;
    }
    let of = Plain::of(message);
    let extensions = &message[of.past_key(1)..];
    let known = if by_id { ID } else { !EXTENDED };
    (extensions[0] & known == QOS & known).then(|| extensions[1])
}

/// The network message `message` with no extension on it or on what it holds, as what reads one here
/// takes it, and the headers of those it had, each without the flag that another follows. A message
/// that nothing here reads with an extension is given back as it is.
fn without_extensions(message: &[u8]) -> (Vec<u8>, Vec<u8>) {
    const INTEREST: u8 = 0x19;
    const FINAL: u8 = 0;
    const RESPONSE_FINAL: u8 = 0x1a;
    const RESPONSE: u8 = 0x1b;
    const REQUEST: u8 = 0x1c;
    const PUSH: u8 = 0x1d;
    const DECLARE: u8 = 0x1e;
    const REPLY: u8 = 0x04;
    const CONSOLIDATED: u8 = 0x20;
    const ERR: u8 = 0x05;
    let mut of = Plain::of(message);
    match message[0] & 0x1f {
        PUSH => {
            of.takes(of.past_key(1));
            of.takes(1);
        }
        REQUEST | RESPONSE => {
            of.takes(of.past_key(of.past_number()));
            let body = of.rest[0];
            match body & 0x1f {
                REPLY => {
                    of.takes(if body & CONSOLIDATED == 0 { 1 } else { 2 });
                    of.takes(1);
                }
                ERR => of.takes(past_encoding(of.rest)),
                _ => of.takes(1),
            }
        }
        RESPONSE_FINAL => of.takes(of.past_number()),
        INTEREST if message[0] & 0x60 != FINAL => {
            const RESTRICTED: u8 = 0x10;
            const NAMED: u8 = 0x20;
            let options = of.past_number();
            let (asks, scope) = (message[options], options + 1);
            of.takes(match asks & (RESTRICTED | NAMED) {
                0 => scope,
                RESTRICTED => scope + 1,
                _ => scope + 2 + usize::from(message[scope + 1]),
            });
        }
        DECLARE if message[0] & 0x20 == 0 => {
            of.takes(1);
            if of.rest[0] & 0x1f == 0 {
                of.takes(of.past_key(of.past_number()));
            }
        }
        _ => return (message.to_vec(), Vec::new()),
    }
    ([&of.plain[..], of.rest].concat(), of.extensions)
}

/// The text of fewer than 24 bytes that begins `octets`, in CBOR.
fn read_text(octets: &[u8]) -> String {
    let (length, text) = match octets[0] & 0x1f {
        24 => (octets[1], &octets[2..]),
        few => (few, &octets[1..]),
    };
    String::from_utf8(text[..usize::from(length)].to_vec()).unwrap()
}

/// The byte string that begins `octets`, in CBOR.
fn read_octets(octets: &[u8]) -> Vec<u8> {
    let (length, rest) = match octets[0] & 0x1f {
        few @ 0..=23 => (usize::from(few), &octets[1..]),
        25 => {
            let length = u16::from_be_bytes([octets[1], octets[2]]);
            (usize::from(length), &octets[3..])
        }
        other => panic!("{other} begins no length these commands have"),
    };
    rest[..length].to_vec()
}

/// A byte string in CBOR.
fn bytes_of(bytes: &[u8]) -> Vec<u8> {
    let mut octets = uint(u16::try_from(bytes.len()).unwrap());
    octets[0] |= 0x40;
    octets.extend(bytes);
    octets
}

/// A text of fewer than 24 bytes in CBOR.
fn text(text: &str) -> Vec<u8> {
    let length = u8::try_from(text.len()).unwrap();
    let mut octets = match length {
        0..24 => vec![0x60 | length],
        _ => vec![0x78, length],
    };
    octets.extend(text.bytes());
    octets
}

impl SystemAdapter for Implementation {
    fn start(&mut self) -> Result<RunsOn, TestSystemFailure> {
        Ok(RunsOn::Virtual)
    }

    fn send(
        &mut self,
        system_port: &str,
        crossing: &Crossing,
        now: Instant,
    ) -> Result<(), TestSystemFailure> {
        let octets = match crossing {
            Crossing::Octets { octets, .. } => octets,
            Crossing::Value(message) => {
                assert_eq!(
                    system_port, "ac",
                    "a message of a codec crosses as its octets"
                );
                let asked = (control::control("ac".to_string()).asked_of)(message);
                match asked.expect("a message of the port") {
                    Asked::Split(split) => {
                        self.first_write = Some(usize::from(split.first_octets));
                    }
                    Asked::Join(more) => self.joined = u16::from(more) + 1,
                    Asked::Hold(held) => self.held(held, now),
                    Asked::Close => panic!("no case ends the one link of an implementation"),
                }
                return Ok(());
            }
        };
        match system_port {
            "ut" => self.told(octets, now),
            "link" => {
                const OPEN: u8 = 0x02;
                let joined = self.joined > 0;
                self.joined = self.joined.saturating_sub(1);
                let batch = &octets[2..];
                if joined && self.fault == Fault::LosesBehindOpen && batch[0] & 0x1f != OPEN {
                    return Ok(());
                }
                self.receives_batch(batch, now);
            }
            other => panic!("{other} is no port of the case"),
        }
        Ok(())
    }

    fn next_input(
        &mut self,
        _until: Option<Instant>,
    ) -> Result<Option<Instant>, TestSystemFailure> {
        let sent = self.sent.iter().map(|(at, ..)| *at);
        let due = self.due().map(|(ends, keeps)| ends.min(keeps));
        Ok(sent.chain(due).min())
    }

    fn take_inputs_due(
        &mut self,
        now: Instant,
    ) -> Result<Vec<(String, Crossing)>, TestSystemFailure> {
        self.idles(now);
        let mut due = Vec::new();
        self.sent.retain(|(at, port, octets)| {
            if *at <= now && port.starts_with("ac") {
                let ended = (control::control(port.to_string()).link_closed)(Closed::Eof);
                due.push((port.to_string(), Crossing::Value(ended)));
            } else if *at <= now {
                let type_name = if *port == "ut" {
                    "tmp_upper"
                } else {
                    "stream_batch"
                };
                let crossing = Crossing::Octets {
                    type_name: type_name.to_string(),
                    octets: octets.clone(),
                };
                due.push((port.to_string(), crossing));
            }
            *at > now
        });
        Ok(due)
    }

    fn close(self: Box<Self>) -> Result<(), TestSystemFailure> {
        Ok(())
    }
}

/// The answers of a pico-family build, but for what a made one does too: it takes the role of a
/// router, offers channels of priorities, and answers the Interests it receives.
fn answers() -> Pics {
    let mut answers = pics("pico");
    for item in ["T-ROLE-ROUTER", "T-QOS", "N-INTEREST"] {
        answers.insert(item.to_string(), PicsAnswer::Support(true));
    }
    answers
}

fn prepared(id: &str) -> Prepared {
    prepare(id, &answers(), &environment()).unwrap()
}

/// The run of the test case of `id`, and what crossed in it.
fn recorded(id: &str, fault: Fault) -> (TestCaseResult, Record) {
    recorded_of(&prepared(id), fault)
}

fn recorded_of(prepared: &Prepared, fault: Fault) -> (TestCaseResult, Record) {
    // Near the largest of 8 bits, so that a few Frames pass it.
    recorded_from(prepared, fault, 120)
}

/// The run of a case over an implementation that states the initial sequence number `begins` in a
/// session of 8 bits.
fn recorded_from(prepared: &Prepared, fault: Fault, begins: u8) -> (TestCaseResult, Record) {
    let case = executable(prepared).unwrap();
    let implementation = Implementation {
        fault,
        link: "link",
        links: vec!["link"],
        sent: Vec::new(),
        handle: 0,
        listens: false,
        is_router: false,
        entities: Vec::new(),
        established: false,
        interests: Vec::new(),
        named: Vec::new(),
        numbered: [5; PRIORITIES],
        cut: [5; PRIORITIES],
        largest: 0,
        begins,
        peer_takes: 0,
        in_datagrams: false,
        patched: false,
        of_priorities: false,
        declared: Vec::new(),
        queries: Vec::new(),
        gets: Vec::new(),
        taken: [[0; PRIORITIES]; 2],
        parted: [[false; PRIORITIES]; 2],
        fragments: Default::default(),
        broken: false,
        staged: None,
        room: None,
        line: Vec::new(),
        owed: None,
        told_qos: None,
        first_write: None,
        joined: 0,
        closed: false,
        itself: false,
        idle: None,
        indicated: 0,
        given: 0,
    };
    let codecs = case.test_case.codecs;
    let adapter: Box<dyn SystemAdapter> = match prepared.entry().configuration.as_str() {
        "CF-ROUTER-TWO" | "CF-ROUTER-THREE" | "CF-ROUTER-PEER" => {
            Box::new(Router::above(implementation))
        }
        "CF-UC-TWO-DIAL" => Box::new(Pair::above(implementation)),
        "CF-UC-FOUR-DIAL" => Box::new(Router::peer_above(implementation)),
        "CF-MC-GROUP" => {
            let stated = prepared.parameters().get("T_BATCH_MCAST");
            let batch = stated.map_or(8192, |size| size.parse().unwrap());
            Box::new(Member::above(implementation, batch))
        }
        _ => Box::new(implementation),
    };
    let recorder = RecordingAdapter::wrapping(adapter, codecs);
    let crossed = recorder.record();
    let result = TestCaseRun::new(
        case.test_case.configuration,
        case.test_case.machines,
        Box::new(recorder),
        Some(instant_of(case.guard)),
        case.module_parameters,
    )
    .with_codecs(codecs)
    .run()
    .expect("a made implementation fails at nothing");
    let record = Record::of(&case.suite, &case.test_case.name, &crossed.lock().unwrap());
    (result, record)
}

fn run(id: &str, fault: Fault) -> TestCaseResult {
    recorded(id, fault).0
}

/// A test case, and the verdict it has over the made implementation without a fault and with each of
/// the faults its file names.
type Judged = (String, Vec<(Fault, Verdict)>);

/// The verdicts of every test case, from the files of `conformance/suite/ats/expected`.
fn verdicts() -> Vec<Judged> {
    let fault = |name: &str| {
        let of = FAULTS.iter().find(|(of, _)| *of == name);
        of.unwrap_or_else(|| panic!("{name} is no fault")).1
    };
    let verdict = |name: &str| {
        let mut words = [Verdict::Pass, Verdict::Fail, Verdict::Inconclusive].into_iter();
        words.find(|of| of.name() == name).expect("a verdict")
    };
    let expected = expected::read(&data_dir("conformance/suite/ats/expected")).unwrap();
    let judged = expected.into_iter().map(|(id, of)| {
        let faulty = of.faults.iter();
        let faulty = faulty.map(|(name, word)| (fault(name), verdict(word)));
        let all = [(Fault::None, Verdict::Pass)].into_iter().chain(faulty);
        (id, all.collect())
    });
    judged.collect()
}

/// The reasons the lower tester of the test case of `id` gives for a fail, each once.
fn reasons_to_fail(id: &str) -> BTreeSet<String> {
    let name = id.to_lowercase().replace('-', "_");
    let path = format!("ats/components/{name}_lt.scxml");
    let source = Source::read(&path, "test-component").unwrap();
    let body = source.body();
    let verdicts = body.iter().flat_map(|node| node.descendants());
    let fails = verdicts
        .filter(|node| is(*node, "setverdict") && attribute(*node, "value") == Some("fail"));
    fails
        .map(|node| {
            let reason = attribute(node, "reason").expect("why a test case fails");
            reason.trim_matches('\'').to_owned()
        })
        .collect()
}

/// The fail of a Join without sizes, which `a_join_without_sizes_is_of_a_member_of_the_default_ones`
/// has said.
const OF_OWN_SIZES: &str =
    "the Push after a Join without S gave no sample, whose sizes are its own";

/// The fail of a Request's id, which `an_id_of_a_request_past_the_agreed_resolution_fails` has
/// said: the answers of [`answers`] state 32 bits, and no id the codec reads is past them.
const OF_THE_RESOLUTION: &str = "the id of the Request does not fit the agreed resolution";

/// The fails of the cases whose question hangs on the PICS, where the answers of [`answers`] ask
/// the other one.
const OF_OTHER_ANSWERS: [(&str, &str); 5] = [
    ("TP-EXT-5", OF_THE_RESOLUTION),
    ("TP-JOIN-3", OF_OWN_SIZES),
    ("TP-REPLY-6", OF_THE_RESOLUTION),
    ("TP-REPLY-7", OF_THE_RESOLUTION),
    ("TP-REQ-2", OF_THE_RESOLUTION),
];

/// The reasons `result` gives for a fail.
fn failed_for(result: &TestCaseResult) -> impl Iterator<Item = &str> {
    let said = result.log.iter();
    said.filter(|line| line.kind == LogKind::Verdict)
        .filter_map(|line| line.detail.strip_prefix("fail "))
}

#[test]
fn every_case_passes_what_conforms_and_not_what_does_not() {
    let listed = cases(&answers()).unwrap();
    let verdicts = verdicts();
    let judged: Vec<&str> = verdicts.iter().map(|(id, _)| id.as_str()).collect();
    let listed: Vec<&str> = listed.iter().map(|case| case.id.as_str()).collect();
    assert_eq!(judged, listed, "every case of the suite is judged here");
    let mut wrong = Vec::new();
    for (id, faults) in &verdicts {
        let mut unseen = reasons_to_fail(id);
        for (_, reason) in OF_OTHER_ANSWERS.iter().filter(|(of, _)| of == id) {
            assert!(unseen.remove(*reason), "{id} says it");
        }
        for (fault, verdict) in faults {
            let result = run(id, *fault);
            for reason in failed_for(&result) {
                unseen.remove(reason);
            }
            if result.verdict != *verdict {
                let (is, log) = (result.verdict, result.log);
                wrong.push(format!("{id} {fault:?}: {is:?}, not {verdict:?}: {log:#?}"));
            }
        }
        // A verdict no made implementation has brought is one nobody has seen the test case give.
        wrong.extend(
            unseen
                .iter()
                .map(|reason| format!("{id}: no fault has it say {reason}")),
        );
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The order keeps two test cases that each bring a fault from writing them at one place.
#[test]
fn every_fault_is_judged_by_a_case_and_stands_in_the_order_of_the_names() {
    assert!(FAULTS.windows(2).all(|two| two[0].0 < two[1].0));
    let verdicts = verdicts();
    for (name, fault) in FAULTS {
        let mut judged = verdicts.iter().flat_map(|(_, faults)| faults);
        assert!(judged.any(|(of, _)| of == fault), "{name}");
    }
}

/// A library picks its initial number at random, and the first message passes the largest number
/// where it begins near it.
#[test]
fn a_skipped_number_is_found_wherever_the_numbers_begin() {
    let prepared = prepared("TP-FRAG-6");
    for begins in 121..=127 {
        for (fault, verdict) in [
            (Fault::None, Verdict::Pass),
            (Fault::CountsFragments, Verdict::Fail),
        ] {
            let (result, _) = recorded_from(&prepared, fault, begins);
            assert_eq!(
                result.verdict, verdict,
                "{fault:?} from {begins}: {:#?}",
                result.log
            );
        }
    }
}

#[test]
fn a_run_asks_the_upper_tester_to_reset_before_it_ends() {
    for (id, _) in &verdicts() {
        let result = run(id, Fault::None);
        let mut sent = result
            .records
            .iter()
            .filter_map(|record| match &record.event {
                TestLogEvent::MessageSent { value, .. } => Some(json::write(value)),
                _ => None,
            });
        let last = sent.next_back().expect("a message sent");
        assert!(last.contains("reset"), "{id}: {last}");
    }
}

/// `crate::execute` holds a send that has no link yet against the test system.
#[test]
fn a_case_sends_on_a_link_it_does_not_dial_once_something_arrived_on_it() {
    let mut sent_on = 0;
    for (id, faults) in &verdicts() {
        let prepared = prepared(id);
        let links = prepared.links().iter();
        let accepted = links.filter(|link| {
            matches!(
                link.end,
                ComponentEnd::Accepts | ComponentEnd::AcceptsNarrow
            )
        });
        // A component names its port as the configuration names the link's.
        let accepted: Vec<&str> = accepted.map(|link| link.name.as_str()).collect();
        for (fault, _) in faults {
            let result = run(id, *fault);
            for link in &accepted {
                let mut heard = false;
                for record in &result.records {
                    match &record.event {
                        TestLogEvent::MessageDetected { port, .. } if port == link => heard = true,
                        TestLogEvent::MessageSent { port, .. } if port == link => {
                            assert!(heard, "{id} {fault:?}: {link}");
                            sent_on += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    assert!(sent_on > 0, "a case sends on a link it accepts");
}

#[test]
fn a_link_has_the_control_port_of_its_component() {
    let controls = |id: &str| -> Vec<Option<String>> {
        let case = executable(&prepared(id)).unwrap();
        let controls = case.links.iter().map(|link| link.control.as_ref());
        controls
            .map(|control| control.map(|control| control.port.clone()))
            .collect()
    };
    assert_eq!(controls("TP-BATCH-1"), [Some("ac".to_string())]);
    assert_eq!(controls("TP-SN-1"), [None]);
    // Of two links, the one it is named after.
    assert_eq!(controls("TP-FRAG-15"), [Some("ac_lt1".to_string()), None]);
}

#[test]
fn a_control_port_that_does_not_say_its_link_is_refused() {
    const PATH: &str = "ats/configurations/tp_batch_1_configuration.scxml";
    let (_, committed) = DOCUMENTS.iter().find(|(path, _)| *path == PATH).unwrap();
    // The component has one port more, of the type `of`.
    let beside = |of: &str| {
        let port = r#"<sce:system-port id="ac" type="AcPort"/>"#;
        let map = r#"<sce:map component="mtc" port="ac" system-port="ac"/>"#;
        assert!(committed.contains(port) && committed.contains(map));
        let other = format!(r#"{port}<sce:system-port id="other" type="{of}"/>"#);
        let mapped = format!(r#"{map}<sce:map component="mtc" port="other" system-port="other"/>"#);
        let text = committed.replace(port, &other).replace(map, &mapped);
        let source = Source::parse(PATH, text.leak(), "test-configuration").unwrap();
        Setting::read(&source).unwrap().control_of("link")
    };
    for of in ["AcPort", "WirePort"] {
        let refused = beside(of).err().expect("a refusal");
        assert!(refused.contains("not one link"), "{of}: {refused}");
    }
    assert!(beside("TmpPort").unwrap().is_some());
}

/// The sizes a Join states by leaving them out are 32 bits, 32 bits and 8192.
#[test]
fn a_join_without_sizes_states_the_default_ones() {
    let mut pics = pics("pico");
    let mut verdict = |item: &str, value: &str| {
        pics.insert(item.to_string(), PicsAnswer::Value(value.to_string()));
        let prepared = prepare("TP-JOIN-1", &pics, &environment()).unwrap();
        recorded_of(&prepared, Fault::StatesNoSizes).0
    };
    for (item, value, expected) in [
        ("T-BATCH-MCAST", "8192", Verdict::Pass),
        ("T-RID-RES", "16", Verdict::Fail),
    ] {
        let result = verdict(item, value);
        assert_eq!(result.verdict, expected, "{item}: {:#?}", result.log);
    }
}

/// An implementation of the default sizes must take the sender of a Join that states none.
#[test]
fn a_join_without_sizes_is_of_a_member_of_the_default_ones() {
    let mut pics = pics("pico");
    let mut verdict = |batch: &str, fault: Fault| {
        let batch = PicsAnswer::Value(batch.to_string());
        pics.insert("T-BATCH-MCAST".to_string(), batch);
        let prepared = prepare("TP-JOIN-3", &pics, &environment()).unwrap();
        recorded_of(&prepared, fault).0
    };
    for (batch, fault, expected) in [
        ("8192", Fault::None, Verdict::Pass),
        ("8192", Fault::TakesUnsizedAsOwn, Verdict::Pass),
        ("8192", Fault::RefusesUnsized, Verdict::Fail),
        ("8191", Fault::None, Verdict::Pass),
        ("8191", Fault::TakesUnsizedAsOwn, Verdict::Fail),
    ] {
        let result = verdict(batch, fault);
        assert_eq!(result.verdict, expected, "{batch}: {:#?}", result.log);
        if fault == Fault::RefusesUnsized {
            let said: Vec<&str> = failed_for(&result).collect();
            assert_eq!(said, [OF_OWN_SIZES]);
        }
    }
}

/// A put of 8192 bytes and its heads needs no Fragment where the batch size of the group holds it.
#[test]
fn a_put_on_a_group_is_judged_by_the_batch_size_its_members_state() {
    let mut pics = pics("pico");
    let mut verdict = |batch: &str, fault: Fault| {
        let batch = PicsAnswer::Value(batch.to_string());
        pics.insert("T-BATCH-MCAST".to_string(), batch);
        let prepared = prepare("TP-BATCH-4", &pics, &environment()).unwrap();
        recorded_of(&prepared, fault).0
    };
    for (batch, fault, expected) in [
        ("2048", Fault::None, Verdict::Pass),
        ("2048", Fault::IgnoresSize, Verdict::Fail),
        ("8192", Fault::None, Verdict::Pass),
        ("8192", Fault::WidensFragments, Verdict::Fail),
        ("8192", Fault::IgnoresSize, Verdict::Fail),
        ("9000", Fault::None, Verdict::Pass),
    ] {
        let result = verdict(batch, fault);
        assert_eq!(
            result.verdict, expected,
            "{batch} {fault:?}: {:#?}",
            result.log
        );
    }
}

/// The first Join states another resolution than the second at the narrowest too, where there is none
/// a step below it.
#[test]
fn the_join_to_be_ignored_states_one_other_resolution() {
    let mut pics = pics("pico");
    let mut stated = |id: &str, frame: &str, request: &str| {
        for (item, bits) in [("T-FSN-RES", frame), ("T-RID-RES", request)] {
            pics.insert(item.to_string(), PicsAnswer::Value(bits.to_string()));
        }
        let prepared = prepare(id, &pics, &environment()).unwrap();
        let (_, record) = recorded_of(&prepared, Fault::TakesAnyMember);
        let sent = record.trace().outputs.as_deref().unwrap();
        let joins = sent.iter().filter_map(|message| match &message.payload {
            TracePayload::Octets(octets) if message.port == "link" && octets[0] & 0x1f == 7 => {
                Some(octets[11])
            }
            _ => None,
        });
        joins.take(2).collect::<Vec<_>>()
    };
    for (id, frame, request, expected) in [
        ("TP-JOIN-5", "8", "32", [0b1001, 0b1000]),
        ("TP-JOIN-5", "16", "32", [0b1000, 0b1001]),
        ("TP-JOIN-5", "64", "8", [0b0010, 0b0011]),
        ("TP-JOIN-6", "32", "8", [0b0110, 0b0010]),
        ("TP-JOIN-6", "32", "16", [0b0010, 0b0110]),
        ("TP-JOIN-6", "8", "64", [0b1000, 0b1100]),
    ] {
        assert_eq!(
            stated(id, frame, request),
            expected,
            "{id}: {frame}, {request}"
        );
    }
}

#[test]
fn a_lease_longer_than_the_case_watches_a_link_is_judged_in_no_way() {
    let mut pics = pics("pico");
    let mut verdict = |lease: &str| {
        let lease = PicsAnswer::Value(lease.to_string());
        pics.insert("T-LEASE".to_string(), lease);
        let prepared = prepare("TP-KA-4", &pics, &environment()).unwrap();
        recorded_of(&prepared, Fault::KeepsNothing).0
    };
    for (lease, expected) in [("11000", Verdict::Fail), ("11001", Verdict::Inconclusive)] {
        let result = verdict(lease);
        assert_eq!(result.verdict, expected, "{lease}: {:#?}", result.log);
    }
}

#[test]
fn three_leases_longer_than_the_case_are_judged_in_no_way() {
    let mut pics = pics("pico");
    for (lease, expected) in [
        ("15000", Verdict::Pass),
        ("15001", Verdict::Inconclusive),
        // One in which the made implementation keeps its link too seldom.
        ("9000", Verdict::Fail),
    ] {
        let of = PicsAnswer::Value(lease.to_string());
        pics.insert("T-LEASE".to_string(), of);
        let prepared = prepare("TP-KA-1", &pics, &environment()).unwrap();
        let (result, _) = recorded_of(&prepared, Fault::None);
        assert_eq!(result.verdict, expected, "{lease}: {:#?}", result.log);
    }
}

/// Turned red by a lease the case has no time to wait three of, or one the tolerance is as long as,
/// judged all the same.
#[test]
fn a_lease_whose_threefold_cannot_be_told_or_waited_for_is_judged_in_no_way() {
    let mut pics = pics("pico");
    let mut verdict = |id: &str, lease: &str, fault| {
        let lease = PicsAnswer::Value(lease.to_string());
        pics.insert("T-LEASE".to_string(), lease);
        let prepared = prepare(id, &pics, &environment()).unwrap();
        recorded_of(&prepared, fault).0
    };
    for (lease, fault, expected) in [
        // The tolerance of the environment.
        ("100", Fault::None, Verdict::Inconclusive),
        ("101", Fault::None, Verdict::Pass),
        ("101", Fault::OutlivesLease, Verdict::Fail),
        ("15000", Fault::None, Verdict::Pass),
        ("15000", Fault::EndsByShorterLease, Verdict::Fail),
        ("15001", Fault::None, Verdict::Inconclusive),
    ] {
        // A link it dialled, and one it took.
        for id in ["TP-LEASE-3", "TP-LEASE-5"] {
            let result = verdict(id, lease, fault);
            assert_eq!(result.verdict, expected, "{id} {lease}: {:#?}", result.log);
        }
    }
}

#[test]
fn an_id_of_a_request_past_the_agreed_resolution_fails() {
    let mut pics = answers();
    let mut run_at = |id: &str, bits: &str| {
        pics.insert("T-RID-RES".to_string(), PicsAnswer::Value(bits.to_string()));
        let prepared = prepare(id, &pics, &environment()).unwrap();
        recorded_of(&prepared, Fault::None).0
    };
    let asked = OF_OTHER_ANSWERS.iter();
    let asked = asked.filter(|(_, reason)| *reason == OF_THE_RESOLUTION);
    for (id, reason) in asked {
        // The made implementation's id is 300.
        let past = run_at(id, "8");
        let said: Vec<&str> = failed_for(&past).collect();
        assert_eq!(past.verdict, Verdict::Fail, "{id}: {:#?}", past.log);
        assert_eq!(said, [*reason], "{id}");
        let fits = run_at(id, "16");
        assert_eq!(fits.verdict, Verdict::Pass, "{id}: {:#?}", fits.log);
    }
}

/// A clock that does not move, which a replay does not wait for.
struct Still;

impl Clock for Still {
    fn elapsed(&self) -> Duration {
        Duration::ZERO
    }
}

#[test]
fn the_record_of_a_run_replays_to_its_verdict() {
    let replay = |id: &str, record: &Record| {
        let mut records = 0;
        let outcome = crate::run(
            &prepared(id),
            Over::Recorded(record),
            Arc::new(Still),
            &mut |_| records += 1,
            &Cancel::default(),
        );
        (outcome, records)
    };
    for (id, faults) in &verdicts() {
        for (fault, _) in faults {
            let (result, record) = recorded(id, *fault);
            let (outcome, records) = replay(id, &record);
            let Outcome::Judged {
                verdict,
                record: again,
                ..
            } = outcome
            else {
                panic!("{id} {fault:?}: {outcome:?}");
            };
            assert_eq!((verdict, &again), (result.verdict, &record), "{id}");
            // The head stands before the records of the run.
            assert_eq!(records, result.records.len() + 1, "{id}");
        }
    }
    let (_, other) = recorded("TP-INIT-1", Fault::None);
    let (outcome, _) = replay("TP-INIT-2", &other);
    let of_record = matches!(&outcome, Outcome::TestSystem { at: At::Record, .. });
    assert!(of_record, "{outcome:?}");
}

#[test]
fn an_executable_carries_what_its_documents_say() {
    let prepared = prepared("TP-OPEN-1");
    let case = executable(&prepared).unwrap();
    assert_eq!(case.suite, "zenoh_conformance");
    assert_eq!(case.test_case.name, prepared.test_case());
    assert_eq!(case.guard, prepared.entry().guard);
    let [link] = &case.links[..] else {
        panic!("one link");
    };
    assert_eq!(
        (link.port.as_str(), link.inbound.as_str()),
        ("link", "stream_batch")
    );
    let channel = case.upper_tester.unwrap();
    assert_eq!(
        (channel.port.as_str(), channel.inbound.as_str()),
        ("ut", "tmp_upper")
    );
    let limit = Structure::committed().unwrap().tmp.limits.message;
    assert_eq!(u64::from(channel.max_octets), limit);
    let read: Vec<&String> = prepared.parameters().keys().collect();
    let mut declared = case.test_case.module_parameters.clone();
    declared.sort();
    assert_eq!(declared.iter().collect::<Vec<_>>(), read);
}

#[test]
fn a_message_of_a_record_is_a_codec_s_octets() {
    let octets = TracePayload::Octets(vec![0, 0]);
    let read = input("link", "stream_batch", &octets);
    assert!(matches!(read, Ok(Crossing::Octets { type_name, .. }) if type_name == "stream_batch"));
    assert!(input("link", "none", &octets).is_err());
    let value = TracePayload::Value(Value::Bool(true));
    let refused = input("link", "stream_batch", &value).unwrap_err();
    assert!(
        refused.reason().contains("recorded as its octets"),
        "{refused}"
    );
    assert!(input("link", "none", &value).is_err());
    let closed = |text: &str| {
        let value = TracePayload::Value(json::parse(text).unwrap());
        input("ac", control::LINK_CLOSED, &value)
    };
    let read = closed(r#"{"how":"eof"}"#);
    let of_schema =
        matches!(&read, Ok(Crossing::Value(read)) if read.type_name() == "ac_link_closed");
    assert!(of_schema, "{read:?}");
    assert!(closed(r#"{"how":"other"}"#).is_err());
    assert!(input("ac", control::LINK_CLOSED, &octets).is_err());
    assert!(decode("none", &[]).is_none());
    assert!(decode("stream_batch", &[1]).unwrap().is_err());
    let read = decode("stream_batch", &[0, 0]).unwrap().unwrap();
    assert_eq!(encode(&read), Some(Ok(vec![0, 0])));
    let written = message(&octets_of(2), Datum::Octets(vec![1, 2]));
    assert_eq!(encode(&written), Some(Ok(vec![1, 2])));
    assert!(codec("tmp/tmp_result.scxml").is_err());
}

#[test]
fn a_configuration_that_does_not_hold_together_is_refused() {
    let read = |body: &str| {
        let imports = r#"
            <sce:import kind="test-component" src="../components/tp_init_1_lt.scxml" as="Lt"/>
            <sce:import kind="test-port-type" src="../ports/tmp_port.scxml" as="Tmp"/>
            <sce:import kind="test-port-type" src="../ports/coord_port.scxml" as="Coord"/>"#;
        let body = format!("{imports}{body}");
        let kind = "test-configuration";
        Setting::read(&source::tests::written(
            "ats/configurations",
            kind,
            "",
            &body,
        ))
    };
    let whole = r#"<sce:mtc type="Lt"/><sce:system-port id="ut" type="Tmp"/>
                   <sce:system-port id="to" type="Coord"/>
                   <sce:map component="mtc" port="ut" system-port="ut"/>"#;
    let setting = read(whole).unwrap();
    assert_eq!(setting.configuration.mtc_type, "Lt");
    assert_eq!(setting.configuration.mappings.len(), 1);
    assert_eq!(setting.inbound("ut").as_deref(), Ok("tmp_upper"));
    assert_eq!(setting.inbound("to").as_deref(), Ok("coord_sync"));
    assert!(setting
        .inbound("none")
        .unwrap_err()
        .contains("no system port"));
    for (from, to, why) in [
        (
            "system-port=\"ut\"",
            "system-port=\"x\"",
            "x is no system port",
        ),
        ("\"mtc\"", "\"other\"", "does not create"),
        (
            "<sce:mtc type=\"Lt\"/>",
            "<sce:ptc type=\"Lt\"/>",
            "<ptc> is no part",
        ),
        ("type=\"Lt\"", "type=\"Tmp\"", "not test-component"),
    ] {
        let refused = read(&whole.replace(from, to)).unwrap_err();
        assert!(refused.contains(why), "{refused}");
    }
}
