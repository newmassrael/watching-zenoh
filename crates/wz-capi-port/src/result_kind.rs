// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! What a call answered when it did not simply succeed, in wz's own words.
//!
//! One set of kinds for every engine and every C ABI. A preset gives each kind its number once,
//! at its boundary, from one table of its own (`wz-capi-pico`'s `result::code`), so the
//! numbers of one preset never become the vocabulary of another, and a preset that answers two
//! kinds with one number still tells them apart to a preset that does not.

macro_rules! result_kinds {
    ($($(#[$doc:meta])* $kind:ident,)*) => {
        /// What a call answered when it did not simply succeed. Each preset's table has a row for
        /// every kind: a kind with no row does not build.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum ResultKind {
            $($(#[$doc])* $kind,)*
        }

        impl ResultKind {
            /// Every kind, in the order declared.
            pub const ALL: &'static [ResultKind] = &[$(ResultKind::$kind,)*];
        }
    };
}

result_kinds! {
    /// A channel was found closed and drained: an end, not a failure.
    ChannelEnded,
    /// A channel was found open and empty.
    ChannelEmpty,
    /// A read of the transport took no input.
    NothingRead,
    /// A failure no other kind names.
    Unspecified,
    /// A reference count would pass its bound.
    CountOverflow,
    /// An argument the call needs was null.
    NullArgument,
    /// A reply names a key the query it answers does not cover.
    KeyOutsideQuery,
    /// A key expression was handed to a session other than the one that declared it.
    KeyOfAnotherSession,
    /// The token the call was handed is spent.
    Cancelled,
    /// The session has no time left to stamp: it already gave the greatest one.
    NoTimestampLeft,
    /// The session is closed, or the loan names no session.
    SessionClosed,
    /// An argument the call cannot use.
    InvalidArgument,
    /// A scout heard no node.
    NoScoutAnswer,
    /// A locator names a scheme the build has no link for.
    LocatorSchemeUnknown,
    /// A locator that does not read.
    LocatorInvalid,
    /// The session opened, and some locator it was to reach did not answer.
    SomeLocatorsUnreached,
    /// The configured mode is none the build opens.
    ModeInvalid,
    /// The session has no transport the call can use.
    NoTransport,
    /// The session could not be opened.
    OpenFailed,
    /// The far end of a session's open answered with sizes past those it was offered.
    OpenSizesRefused,
    /// What the call was to send was not sent.
    SendFailed,
    /// A peer sent a message the session did not expect.
    MessageUnexpected,
    /// The transport could not be read.
    ReadFailed,
    /// A read of one message ended before the message did.
    ReadIncomplete,
    /// A read did not end by its deadline.
    ReadDeadlinePassed,
    /// A store the call needs has no room left: the heap or a bounded table.
    NoRoom,
    /// A read found fewer bytes than it was to read, or a seek a position outside the bytes.
    ReadShort,
    /// The bytes read are not a value of the type asked for, or more than one.
    ValueMismatch,
    /// The bytes do not decode as the encoded form they were read as.
    DecodeFailed,
    /// A configured value the object refuses.
    ConfigValueInvalid,
    /// A config could not keep the value it was given.
    ConfigNotKept,
    /// A task the call was to start was not started.
    TaskNotSpawned,
    /// The system refused the thread a task needs.
    TaskFailed,
    /// The call names an entity the session does not hold.
    EntityUnknown,
    /// The system refused what the call asked of it.
    SystemFailed,
    /// A wait ended at its deadline.
    TimedOut,
    /// A key expression has an empty chunk.
    KeyChunkEmpty,
    /// A key expression has a star inside a chunk.
    KeyStarsInChunk,
    /// A key expression has a dollar after a dollar or a star.
    KeyDollarAfterDollarOrStar,
    /// A key expression holds a `#` or a `?`.
    KeySharpOrQmark,
    /// A key expression has a dollar that opens no wildcard.
    KeyUnboundDollar,
    /// A key expression has a lone `$*` chunk, which its canon form writes `*`.
    KeyLoneDollarStar,
    /// A key expression has a `*` chunk after a `**` one, which its canon form writes `*/**`.
    KeySingleStarAfterDoubleStar,
    /// A key expression has a `**` chunk after a `**` one, which its canon form writes `**`.
    KeyDoubleStarAfterDoubleStar,
    /// The build's policy does not allow what was asked.
    PolicyOff,
    /// The engine, or this build of it, does not do what was asked.
    Unsupported,
    /// A look-up found nothing.
    NotFound,
    /// What the call changes is in use.
    Busy,
    /// A close's deadline passed: the session stays closing.
    SessionClosing,
    /// A receiver does not tell what a wait for the sends asks.
    SendNotTold,
    /// Something sent was lost since the program last looked.
    SendLost,
    /// Some of what was sent did not get as far as asked in the time given.
    SendNotYet,
    /// A scout asked from inside a scout.
    ScoutReentered,
    /// A step asked of a session its read task steps.
    ReadTaskRuns,
    /// A read task asked of a session the application drives.
    AppDriven,
    /// The drive's work asked on a thread other than the drive thread.
    NotDriveThread,
    /// A step asked from inside a step.
    StepReentered,
    /// The session's id was to come from an address the node is given none of.
    NoOwnedAddress,
    /// A close found the session still owing its program an answer.
    ClosePending,
    /// The session was opened to start later and is not started.
    SessionNotStarted,
    /// The program's transport holds no such link.
    LinkUnknown,
    /// The link is not up yet.
    LinkNotOpen,
    /// The link is closing or closed.
    LinkClosed,
    /// The call does not apply to the link's kind.
    LinkKind,
    /// The link already queues its bound.
    LinkFull,
    /// The session could not tell two groups' datagrams apart.
    GroupDestinationUnknown,
    /// A closed key set refused a key that is not one of it.
    KeyOutsideSet,
    /// A closed key set declares no entity of this kind on the key.
    KeyRoleUndeclared,
    /// A field path names no field the payload addresses.
    PayloadPath,
    /// A value of another type than its field's.
    PayloadType,
    /// A value that does not fit its field, or an index past the end.
    PayloadRange,
    /// The field is not set.
    PayloadAbsent,
    /// The bytes are not a message of the schema.
    PayloadWire,
    /// A door of the log called from inside the log's sink.
    LogReentered,
    /// A session's open asked for a behaviour the program did not name.
    BehaviourUnnamed,
    /// The process's instruments are not open yet.
    ProcessNotOpen,
    /// The process's instruments were given back.
    ProcessReleased,
}

#[cfg(test)]
mod tests {
    use super::ResultKind;

    /// Every kind is listed once in `ALL`, which the tables of the presets are checked against.
    /// Turned red by a kind declared twice in the list.
    #[test]
    fn every_kind_is_listed_once() {
        for (at, kind) in ResultKind::ALL.iter().enumerate() {
            assert!(
                !ResultKind::ALL[..at].contains(kind),
                "{kind:?} is listed twice"
            );
        }
        assert_eq!(ResultKind::ALL.len(), 73);
    }
}
