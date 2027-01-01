// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! `z_result_t` — the pico return-code type.
//!
//! zenoh-pico declares `typedef int8_t z_result_t;`
//! (`include/zenoh-pico/utils/result.h:35`), with `Z_OK = 0`
//! (`_Z_RES_OK = 0`) and `_Z_ERR_GENERIC = -128` / `_Z_ERR_NULL = -127`.
//! Every exported function returning a status returns this `i8`, so a C
//! caller's `if (z_open(...) < 0)` check works unchanged.

/// The pico status type: `int8_t`.
pub type ZResult = i8;

pub use crate::result_kind::ResultKind;

// The one table of the preset: a row per kind, the number zenoh-pico answers it with
// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `} _z_res_t;`), and wz's own codes
// with theirs (`zext/errors.h`). The match is the kind's whole enum, so a kind without a row does
// not build, and a second row of a kind is a pattern clippy refuses as unreachable.
macro_rules! code_table {
    ($($kind:ident => $pico:literal;)*) => {
        /// The number this library answers `kind` with: the one place a kind becomes a number.
        pub const fn code(kind: ResultKind) -> ZResult {
            match kind {
                $(ResultKind::$kind => $pico,)*
            }
        }
    };
}

code_table! {
    ChannelEnded => 1;
    ChannelEmpty => 2;
    NothingRead => 3;
    Unspecified => -128;
    CountOverflow => -74;
    NullArgument => -127;
    KeyOutsideQuery => -108;
    KeyOfAnotherSession => -70;
    Cancelled => -69;
    NoTimestampLeft => -68;
    SessionClosed => -73;
    InvalidArgument => -75;
    NoScoutAnswer => -87;
    LocatorSchemeUnknown => -92;
    LocatorInvalid => -91;
    SomeLocatorsUnreached => -104;
    ModeInvalid => -90;
    NoTransport => -103;
    OpenFailed => -102;
    OpenSizesRefused => -101;
    SendFailed => -100;
    MessageUnexpected => -117;
    ReadFailed => -99;
    ReadIncomplete => -97;
    ReadDeadlinePassed => -120;
    NoRoom => -78;
    ReadShort => -76;
    ValueMismatch => -72;
    DecodeFailed => -119;
    ConfigValueInvalid => -89;
    ConfigNotKept => -95;
    TaskNotSpawned => -121;
    TaskFailed => -79;
    EntityUnknown => -110;
    SystemFailed => -80;
    TimedOut => -71;
    KeyChunkEmpty => -4;
    KeyStarsInChunk => -5;
    KeyDollarAfterDollarOrStar => -6;
    KeySharpOrQmark => -7;
    KeyUnboundDollar => -8;
    KeyLoneDollarStar => -1;
    KeySingleStarAfterDoubleStar => -2;
    KeyDoubleStarAfterDoubleStar => -3;
    PolicyOff => -9;
    Unsupported => -10;
    NotFound => -11;
    Busy => -12;
    SessionClosing => -13;
    SendNotTold => -14;
    SendLost => -15;
    SendNotYet => -16;
    ScoutReentered => -17;
    ReadTaskRuns => -18;
    AppDriven => -19;
    NotDriveThread => -20;
    StepReentered => -21;
    NoOwnedAddress => -22;
    ClosePending => -23;
    SessionNotStarted => -24;
    LinkUnknown => -25;
    LinkNotOpen => -26;
    LinkClosed => -27;
    LinkKind => -28;
    LinkFull => -29;
    GroupDestinationUnknown => -31;
    KeyOutsideSet => -33;
    KeyRoleUndeclared => -34;
    PayloadPath => -41;
    PayloadType => -42;
    PayloadRange => -43;
    PayloadAbsent => -44;
    PayloadWire => -45;
    LogReentered => -49;
    BehaviourUnnamed => -53;
    ProcessNotOpen => -57;
    ProcessReleased => -58;
}

/// Success. Matches pico `Z_OK` / `_Z_RES_OK`.
pub const Z_OK: ZResult = 0;

/// A channel `recv` found the channel closed and drained. Matches pico
/// `_Z_RES_CHANNEL_CLOSED` / `Z_CHANNEL_DISCONNECTED` = 1
/// (`utils/result.h:40-41`).
///
/// POSITIVE, unlike every error below: pico's channel loop is
/// `while (z_recv(..) == Z_OK)`, so a channel that ends must not read as a
/// failure to a caller testing `< 0`.
pub const Z_RES_CHANNEL_CLOSED: ZResult = code(ResultKind::ChannelEnded);

/// A channel `try_recv` found the channel open but empty. Matches pico
/// `_Z_RES_CHANNEL_NODATA` / `Z_CHANNEL_NODATA` = 2 (`utils/result.h:42-43`).
pub const Z_RES_CHANNEL_NODATA: ZResult = code(ResultKind::ChannelEmpty);

/// Generic failure. Matches pico `_Z_ERR_GENERIC` (`utils/result.h:101`).
pub const Z_ERR_GENERIC: ZResult = code(ResultKind::Unspecified);

/// A refcount increment passed pico's lazy `INT32_MAX` bound. Matches pico
/// `_Z_ERR_OVERFLOW` (`utils/result.h:96`).
pub const Z_ERR_OVERFLOW: ZResult = code(ResultKind::CountOverflow);

/// A required argument was NULL. Matches pico `_Z_ERR_NULL`
/// (`utils/result.h:100`).
pub const Z_ERR_NULL: ZResult = code(ResultKind::NullArgument);

/// A reply keyexpr is not covered by the query it answers. Matches pico
/// `_Z_ERR_KEYEXPR_NOT_MATCH` (`utils/result.h:63`) EXACTLY, rather than
/// collapsing onto [`Z_EINVAL`]: this is the one code a queryable is
/// expected to branch on (`z_query_reply` is the only place pico raises it,
/// `src/net/primitives.c:439`), so a C program that checks for it must see it.
pub const Z_ERR_KEYEXPR_NOT_MATCH: ZResult = code(ResultKind::KeyOutsideQuery);

/// `z_undeclare_keyexpr` was handed a keyexpr another session declared.
/// Matches pico `_Z_ERR_KEYEXPR_DECLARED_ON_ANOTHER_SESSION`
/// (`include/zenoh-pico/utils/result.h`) EXACTLY, for the reason the two codes
/// around it are not collapsed: it is the one answer that tells a caller its
/// retraction went to the wrong session rather than failed.
pub const Z_ERR_KEYEXPR_DECLARED_ON_ANOTHER_SESSION: ZResult =
    code(ResultKind::KeyOfAnotherSession);

/// A get was issued with a cancellation token that had ALREADY cancelled.
/// Matches pico `Z_ERR_CANCELLED` (`utils/result.h:98`) EXACTLY, for the reason
/// [`Z_ERR_KEYEXPR_NOT_MATCH`] is not collapsed either: it is a code the caller
/// is expected to branch on. Upstream raises it from
/// `_z_cancellation_token_add_on_cancel_handler`
/// (`src/session/cancellation.c:171-181`) and returns it out of `_z_query`
/// without sending a Query, so a C program that hands over a spent token must
/// see this rather than a generic failure or a success.
pub const Z_ERR_CANCELLED: ZResult = code(ResultKind::Cancelled);

/// `z_timestamp_new` has no time left to give: the session already gave the greatest one there
/// is, and every time it gives is greater than the last. Matches pico
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_ERR_TIMESTAMP_GENERATION_FAILED = -68,`) EXACTLY, the code pico's own `z_timestamp_new`
/// returns for it.
pub const Z_ERR_TIMESTAMP_GENERATION_FAILED: ZResult = code(ResultKind::NoTimestampLeft);

/// The session this call names is closed, or is not a session at all. Matches
/// pico `_Z_ERR_SESSION_CLOSED` (`utils/result.h`) EXACTLY: a caller declaring a
/// listener branches on it to learn the declaration was refused for want of a
/// live session, which [`Z_EINVAL`] cannot say.
pub const Z_ERR_SESSION_CLOSED: ZResult = code(ResultKind::SessionClosed);

/// An argument the call cannot use: a value out of its range, text it cannot read, an identifier
/// that names nothing the library gave or declares, an object in a state the call cannot take.
/// Matches pico `Z_EINVAL`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_INVALID = -75,`) EXACTLY,
/// the one code for it: every door of this library answers it for an argument it cannot use, as
/// zenoh-pico's own doors do (rule E2 of `docs/design/zext-conventions.md`).
pub const Z_EINVAL: ZResult = code(ResultKind::InvalidArgument);

/// A `z_open` whose config names no locator scouted and nobody answered. Matches
/// pico `_Z_ERR_SCOUT_NO_RESULTS` (`utils/result.h`), which `_z_open` returns for
/// a scout that found nothing and for a build that cannot scout at all
/// (`vendor/zenoh-pico/src/net/session.c` @ `ret = _Z_ERR_SCOUT_NO_RESULTS;`).
pub const Z_ERR_SCOUT_NO_RESULTS: ZResult = code(ResultKind::NoScoutAnswer);

/// A `z_open` whose `listen` locator names a kind of link this build has none of. Matches
/// pico `_Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN` (`utils/result.h`), which its listen link
/// answers when no link it carries takes the endpoint (`vendor/zenoh-pico/src/link/link.c` @
/// `ret = _Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN;`): a multicast group in a build without the
/// multicast transport, a scheme no link serves (MEASURED on the real library: `nope/...` and,
/// in a build without its raweth transport, `reth/...`).
pub const Z_ERR_CONFIG_LOCATOR_SCHEMA_UNKNOWN: ZResult = code(ResultKind::LocatorSchemeUnknown);

/// A `z_open` whose config states more than one locator to listen on, which pico's open refuses
/// (`vendor/zenoh-pico/src/net/session.c` @
/// `_Z_ERROR("Multiple listen locators are not supported in zenoh-pico");`), or in a build with
/// `listen-set` more than the build's `MAX_LISTENS`, or whose every
/// connect locator is one pico's reading of a locator refuses
/// (`vendor/zenoh-pico/src/link/link.c` @ `ret = _Z_ERR_CONFIG_LOCATOR_INVALID;`); and a `z_scout`
/// whose group locator that reading refuses. Matches
/// pico `_Z_ERR_CONFIG_LOCATOR_INVALID`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_ERR_CONFIG_LOCATOR_INVALID = -91,`).
pub const Z_ERR_CONFIG_LOCATOR_INVALID: ZResult = code(ResultKind::LocatorInvalid);

/// A `z_open` of a peer told to fail when it cannot reach every locator it connects to
/// (`Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY`) whose session opened, but one of those locators did
/// not answer by the connect timeout. Matches pico `_Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY = -104,`), which its peer open answers then
/// (`vendor/zenoh-pico/src/net/session.c` @
/// `return _Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY;`).
pub const Z_ERR_TRANSPORT_OPEN_PARTIAL_CONNECTIVITY: ZResult =
    code(ResultKind::SomeLocatorsUnreached);

/// A `z_open` whose config's mode is neither `client` nor `peer` (`router` among them: pico has
/// no router role). Matches pico `_Z_ERR_CONFIG_INVALID_MODE` (`utils/result.h`), which its
/// open answers for such a mode (`vendor/zenoh-pico/src/net/session.c` @
/// `ret = _Z_ERR_CONFIG_INVALID_MODE;`).
pub const Z_ERR_CONFIG_INVALID_MODE: ZResult = code(ResultKind::ModeInvalid);

/// The session has no transport to do this on: a client whose link is gone and has not come
/// back. Matches pico `_Z_ERR_TRANSPORT_NOT_AVAILABLE` (`utils/result.h`), which its three
/// `zp_batch_*` answer when `_z_transport_get_common` finds the transport cleared
/// (`vendor/zenoh-pico/src/transport/transport.c` @ `_Z_ERROR_RETURN(_Z_ERR_TRANSPORT_NOT_AVAILABLE);`;
/// MEASURED on the real library by `tests/z_api_batching_test.c`).
pub const Z_ERR_TRANSPORT_NOT_AVAILABLE: ZResult = code(ResultKind::NoTransport);

/// Open-debt item 911 (found on the way) — a `z_open` whose listen or connect link could not be
/// opened, and a `z_scout` of a host with no interface to ask by. Matches pico
/// `_Z_ERR_TRANSPORT_OPEN_FAILED` (`utils/result.h`), which its link answers when the link it took
/// does not open (`vendor/zenoh-pico/src/link/link.c` @
/// `ret = _Z_ERR_TRANSPORT_OPEN_FAILED;`; MEASURED on the real library: a listen on a port held
/// elsewhere, a client connect to a port nobody listens on).
pub const Z_ERR_TRANSPORT_OPEN_FAILED: ZResult = code(ResultKind::OpenFailed);

/// A `z_open` whose peer answered with a resolution or a batch size past the one it was offered.
/// Matches pico `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION = -101,`), which its open answers for each of the three
/// sizes of an InitAck (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `ret = _Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION;`).
pub const Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION: ZResult = code(ResultKind::OpenSizesRefused);

/// A put or delete the session did not send: its congestion control let it be dropped, and
/// another sender held the transmit lock (here, the conduit or the session) it needed. Matches
/// pico `_Z_ERR_TRANSPORT_TX_FAILED`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_TRANSPORT_TX_FAILED = -100,`),
/// which its put answers for a send that failed
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `if (_z_send_n_msg(zn, &msg, reliability, cong_ctrl, NULL) != _Z_RES_OK) {`), as its dropping
/// send does on a held lock (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `_Z_INFO("Dropping zenoh message because of congestion control");`).
pub const Z_ERR_TRANSPORT_TX_FAILED: ZResult = code(ResultKind::SendFailed);

/// A `z_open` whose dialled link the far end answered out of step: a message other than the next
/// of the handshake where its answer should come, a Close among them, as a node answers that
/// refuses the link. Matches pico `_Z_ERR_MESSAGE_UNEXPECTED`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_MESSAGE_UNEXPECTED = -117,`),
/// which its open answers then (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
/// `_Z_ERROR_RETURN(_Z_ERR_MESSAGE_UNEXPECTED);`).
pub const Z_ERR_MESSAGE_UNEXPECTED: ZResult = code(ResultKind::MessageUnexpected);

/// A `z_open` whose dialled link was lost before the far end answered its handshake. Matches
/// pico `_Z_ERR_TRANSPORT_RX_FAILED`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_TRANSPORT_RX_FAILED = -99,`),
/// which its open answers for a read of the handshake that found the link gone
/// (`vendor/zenoh-pico/src/transport/common/rx.c` @ `return _Z_ERR_TRANSPORT_RX_FAILED;`).
pub const Z_ERR_TRANSPORT_RX_FAILED: ZResult = code(ResultKind::ReadFailed);

/// A single read (`zp_read` with `single_read`) that found no message on its link. Matches pico
/// `_Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES = -97,`), which its single read of a stream answers for a
/// receive that brought too few bytes for a message's length
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `ret = _Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES;`).
pub const Z_ERR_TRANSPORT_NOT_ENOUGH_BYTES: ZResult = code(ResultKind::ReadIncomplete);

/// A read (`zp_read`) that found nothing to process: not an error, so positive. Matches pico
/// `_Z_NO_DATA_PROCESSED` (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_NO_DATA_PROCESSED = 3,`), which its read answers when its link held no whole batch
/// (`vendor/zenoh-pico/src/transport/unicast/read.c` @ `return _Z_NO_DATA_PROCESSED;`).
pub const Z_NO_DATA_PROCESSED: ZResult = code(ResultKind::NothingRead);

/// A `z_open` whose dialled link the far end held and did not answer within the open's bound.
/// Matches pico `_Z_ERR_TRANSPORT_RX_DURATION_EXPIRED`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_ERR_TRANSPORT_RX_DURATION_EXPIRED = -120,`), which its open answers for a read of the
/// handshake past its deadline (`vendor/zenoh-pico/src/transport/common/rx.c` @
/// `ret = _Z_ERR_TRANSPORT_RX_DURATION_EXPIRED;`).
pub const Z_ERR_TRANSPORT_RX_DURATION_EXPIRED: ZResult = code(ResultKind::ReadDeadlinePassed);

/// An allocation failed. Matches pico `_Z_ERR_SYSTEM_OUT_OF_MEMORY`
/// (`utils/result.h`).
pub const Z_ERR_SYSTEM_OUT_OF_MEMORY: ZResult = code(ResultKind::NoRoom);

/// A read that found fewer bytes than it was to read, or a seek to a position outside the bytes.
/// Matches pico `_Z_ERR_DID_NOT_READ`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_DID_NOT_READ = -76,`), which
/// its reader's seek and its deserializers answer
/// (`vendor/zenoh-pico/src/collections/bytes.c` @ `if (offset > 0) _Z_ERROR_RETURN(_Z_ERR_DID_NOT_READ);`).
pub const Z_ERR_DID_NOT_READ: ZResult = code(ResultKind::ReadShort);

/// The bytes are not one value of the type asked for: a payload longer than the value, or a bool
/// above 1. Matches pico `Z_EDESERIALIZE`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `Z_EDESERIALIZE = -72,`), which its
/// whole-payload deserializers answer
/// (`vendor/zenoh-pico/src/api/serialization.c` @ `err = Z_EDESERIALIZE;`).
pub const Z_EDESERIALIZE: ZResult = code(ResultKind::ValueMismatch);

/// A length that does not decode: cut short, or past this host's `size_t`. Matches pico
/// `_Z_ERR_MESSAGE_DESERIALIZATION_FAILED`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_ERR_MESSAGE_DESERIALIZATION_FAILED = -119,`), which its sequence length's decode answers
/// (`vendor/zenoh-pico/src/protocol/codec.c` @ `res = _Z_ERR_MESSAGE_DESERIALIZATION_FAILED;`).
pub const Z_ERR_MESSAGE_DESERIALIZATION_FAILED: ZResult = code(ResultKind::DecodeFailed);

/// A value the caller configured an object with is refused. Matches pico
/// `_Z_ERR_CONFIG_INVALID_VALUE` (`utils/result.h`). Kept apart from
/// [`Z_EINVAL`] where one door refuses both: the segment sender's
/// `zext_segment_sender_new` answers this for a profile or values text it
/// refuses, and `Z_EINVAL` for an argument it cannot read at all.
pub const Z_ERR_CONFIG_INVALID_VALUE: ZResult = code(ResultKind::ConfigValueInvalid);

/// A config's insert could not keep the value. Matches pico
/// `_Z_ERR_CONFIG_FAILED_INSERT` (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @
/// `_Z_ERR_CONFIG_FAILED_INSERT = -95,`), which its insert answers when the value is not kept: here
/// a new key past the config's rows or a value past its text.
pub const Z_ERR_CONFIG_FAILED_INSERT: ZResult = code(ResultKind::ConfigNotKept);

/// A periodic job the declaration needs was not started. Matches pico `_Z_ERR_FAILED_TO_SPAWN_TASK`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_FAILED_TO_SPAWN_TASK = -121,`),
/// which an advanced publisher whose heartbeat's task is refused answers
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @ `return _Z_ERR_FAILED_TO_SPAWN_TASK;`).
pub const Z_ERR_FAILED_TO_SPAWN_TASK: ZResult = code(ResultKind::TaskNotSpawned);

/// The entity a call acts on is no longer declared: its declaration was retracted, or its
/// session let it go. Matches pico `_Z_ERR_ENTITY_UNKNOWN`
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_ENTITY_UNKNOWN = -110,`),
/// which its undeclaration of a subscriber answers for one it no longer holds
/// (`vendor/zenoh-pico/src/net/primitives.c` @
/// `z_result_t _z_undeclare_subscriber(_z_subscriber_t *sub) {`).
pub const Z_ERR_ENTITY_UNKNOWN: ZResult = code(ResultKind::EntityUnknown);

/// The system refused. Matches pico `_Z_ERR_SYSTEM_GENERIC` (`utils/result.h:84`), what
/// `_Z_CHECK_SYS_ERR` returns for any non-zero `pthread_*` result, and what a config file the
/// system would not read answers. Reproduced exactly rather than collapsed onto
/// [`Z_ERR_GENERIC`]: a caller distinguishing "the system refused" from "zenoh refused" reads this
/// code, and pico's own value is the only one that answers correctly. A code of every build, as
/// the calls that answer it are not all of the multi-threaded arm.
pub const Z_ERR_SYSTEM_GENERIC: ZResult = code(ResultKind::SystemFailed);

/// A wait reached its deadline. Matches pico `Z_ETIMEDOUT` (`utils/result.h:96`): the one
/// non-generic outcome `z_condvar_wait_until` reports, and the reason it exists as a distinct
/// export from `z_condvar_wait`.
pub const Z_ETIMEDOUT: ZResult = code(ResultKind::TimedOut);

/// The system gave no thread a task needs: what pico's Windows `_z_task_init` reports when
/// `CreateThread` returns no handle. Matches pico
/// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_SYSTEM_TASK_FAILED = -79,`).
pub const Z_ERR_SYSTEM_TASK_FAILED: ZResult = code(ResultKind::TaskFailed);

// zenoh-pico's key expression canon statuses that `z_keyexpr_is_canon` and a refused key are
// answered with, by its public names (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
// `Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR = -8`). The library's own codes keep out of -8 to -1
// for them (`zext/errors.h`).

/// A key expression with an empty chunk (pico `Z_KEYEXPR_CANON_EMPTY_CHUNK`).
pub const Z_KEYEXPR_CANON_EMPTY_CHUNK: ZResult = code(ResultKind::KeyChunkEmpty);
/// A key expression with a star inside a chunk (pico `Z_KEYEXPR_CANON_STARS_IN_CHUNK`).
pub const Z_KEYEXPR_CANON_STARS_IN_CHUNK: ZResult = code(ResultKind::KeyStarsInChunk);
/// A dollar after a dollar or a star (pico `Z_KEYEXPR_CANON_DOLLAR_AFTER_DOLLAR_OR_STAR`).
pub const Z_KEYEXPR_CANON_DOLLAR_AFTER_DOLLAR_OR_STAR: ZResult =
    code(ResultKind::KeyDollarAfterDollarOrStar);
/// A `#` or a `?` (pico `Z_KEYEXPR_CANON_CONTAINS_SHARP_OR_QMARK`).
pub const Z_KEYEXPR_CANON_CONTAINS_SHARP_OR_QMARK: ZResult = code(ResultKind::KeySharpOrQmark);
/// A dollar that opens no wildcard (pico `Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR`).
pub const Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR: ZResult = code(ResultKind::KeyUnboundDollar);
/// A lone `$*` chunk, which the canon form writes `*` (pico `Z_KEYEXPR_CANON_LONE_DOLLAR_STAR`).
pub const Z_KEYEXPR_CANON_LONE_DOLLAR_STAR: ZResult = code(ResultKind::KeyLoneDollarStar);
/// A `*` chunk after a `**` one (pico `Z_KEYEXPR_CANON_SINGLE_STAR_AFTER_DOUBLE_STAR`).
pub const Z_KEYEXPR_CANON_SINGLE_STAR_AFTER_DOUBLE_STAR: ZResult =
    code(ResultKind::KeySingleStarAfterDoubleStar);
/// A `**` chunk after a `**` one (pico `Z_KEYEXPR_CANON_DOUBLE_STAR_AFTER_DOUBLE_STAR`).
pub const Z_KEYEXPR_CANON_DOUBLE_STAR_AFTER_DOUBLE_STAR: ZResult =
    code(ResultKind::KeyDoubleStarAfterDoubleStar);

// The library's own codes. They lie in -64 to -9: zenoh-pico's result codes run from -128 to -65
// (`vendor/zenoh-pico/include/zenoh-pico/utils/result.h` @ `_Z_ERR_NOT_READY = -65,`), and -8 to
// -1 are its key expression canon statuses, which `z_keyexpr_is_canon` and the canonizing doors
// answer as a `z_result_t`
// (`vendor/zenoh-pico/include/zenoh-pico/api/constants.h` @
// `Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR = -8`). Each domain holds a band, and a new code takes
// the next free value of one of its domain's bands; `zext/errors.h` states the bands (rule E3 of
// `docs/design/zext-conventions.md`), and `tests::every_code_has_a_public_name` holds the two
// in step.

// -9 to -16: what any door answers.

/// A wz door (`zext.h`) was asked for something this build's policy does not
/// allow: a get addressed to one node (`zext_get`'s destination) while the
/// `targeted-query` policy is off. Nothing was sent. Not `Z_EINVAL`, which says
/// the value is wrong: the same call is right in a build whose policy is on.
pub const ZEXT_ERR_POLICY_OFF: ZResult = code(ResultKind::PolicyOff);

/// The engine the session runs on does not do what a wz door asked: the
/// cooperative engine watches no peer's declarations, and a build without a plane
/// hears no declaration of it. Nothing was declared or sent.
pub const ZEXT_ERR_UNSUPPORTED: ZResult = code(ResultKind::Unsupported);

/// A look-up found nothing: no message of the catalog is put on the key, has the id or no node
/// has the name the call gives, a message carries no node of the link it came over, a publisher
/// was declared with no encoding. Nothing was written. Not `Z_EINVAL`: the argument is one the
/// door takes, and "none" is an answer a program branches on.
pub const ZEXT_ERR_NOT_FOUND: ZResult = code(ResultKind::NotFound);

/// What the call changes is in use and was left as it was: another thread changes it, or a write is
/// still being sent with it. The same call is taken once that is over. And of a write that states
/// a retry (`crate::publish_retry`): no link had room for it on any pass, so nothing took it. And of
/// a declaration: its bound has room for it, and every slot of its table waits for a peer to be told
/// that an earlier entity went.
pub const ZEXT_ERR_BUSY: ZResult = code(ResultKind::Busy);

/// `zext_close` under `ZEXT_CLOSE_STAY_CLOSING` with a `timeout_ms`: the close's deadline passed
/// before the session's threads and the callbacks in flight ended. Nothing of the session was let
/// go of; it stays closing and refuses what a closed session refuses, and the same call goes on.
pub const ZEXT_ERR_SESSION_CLOSING: ZResult = code(ResultKind::SessionClosing);

/// `zext_session_send_wait` was asked to wait for what a receiver does not tell: nothing was waited
/// for.
pub const ZEXT_ERR_SEND_NOT_TOLD: ZResult = code(ResultKind::SendNotTold);

/// `zext_session_send_wait`: something the session was given to send was lost since the program last
/// looked.
pub const ZEXT_ERR_SEND_LOST: ZResult = code(ResultKind::SendLost);

/// `zext_session_send_wait`: some of what the session was given to send did not get as far as asked in
/// the time given. It stays where it is and may get there yet.
pub const ZEXT_ERR_SEND_NOT_YET: ZResult = code(ResultKind::SendNotYet);

// -17 to -24: a session's open, its scout, its drive and its step.

/// Answered by no door: each scout's window lies in storage lent for its call, so a scout asked
/// from inside a scout's callback runs a window of its own. Kept, as a code once given, so a program
/// that names it still builds.
pub const ZEXT_ERR_SCOUT_REENTERED: ZResult = code(ResultKind::ScoutReentered);

/// A step of a session the program runs on its own cycle (`zext_session_step`) was asked while
/// the session's read task runs, which steps the session itself: nothing was read.
pub const ZEXT_ERR_READ_TASK_RUNS: ZResult = code(ResultKind::ReadTaskRuns);

/// A start of the read task (`zp_start_read_task`) was asked of a session the application drives
/// (`zext_config_set_drive`), which no thread of the library drives: nothing was started.
pub const ZEXT_ERR_APP_DRIVEN: ZResult = code(ResultKind::AppDriven);

/// A call whose work is the drive's own (a step, the close) was made on a thread other than the
/// drive thread of a session the application drives, or a session was opened over a transport
/// another thread's session holds bound: nothing was done.
pub const ZEXT_ERR_NOT_DRIVE_THREAD: ZResult = code(ResultKind::NotDriveThread);

/// A step of a session the application drives was asked from inside a step of it or a call into
/// its transport: nothing was done.
pub const ZEXT_ERR_STEP_REENTERED: ZResult = code(ResultKind::StepReentered);

/// `z_open` was to derive the session's zid from the node's own address (`zid-derivation` =
/// `address-ports`) and the config gives it none: no `zext/owned-address`, no listener that binds
/// an address of the node's and no stated zid. Nothing was dialled or bound.
pub const ZEXT_ERR_NO_OWNED_ADDRESS: ZResult = code(ResultKind::NoOwnedAddress);

/// `zext_close` under `ZEXT_CLOSE_PENDING_REFUSE` found the session still owing its program a
/// get's end or a query's Final: the session was not closed and stays open.
pub const ZEXT_ERR_CLOSE_PENDING: ZResult = code(ResultKind::ClosePending);

/// A read task was asked of a session opened prepared (`zext_open` with `ZEXT_OPEN_START_LATER`)
/// and not started yet (`zext_session_start`): the start of the library's task
/// (`zp_start_read_task`) or the run of the program's (`zext_session_task_run`, which stays
/// armed), or a write or a get (a put, a delete, a publisher's put or delete, a get). Nothing was
/// started, read or sent.
pub const ZEXT_ERR_SESSION_NOT_STARTED: ZResult = code(ResultKind::SessionNotStarted);

// -25 to -32: the program's own transport.

/// A call of the program's into its transport (`zext_transport_*`) named a link the transport
/// does not hold: it never did, or the session has let it go.
pub const ZEXT_ERR_LINK_UNKNOWN: ZResult = code(ResultKind::LinkUnknown);

/// A call of the program's into its transport named a link that is not up yet: bytes or an accept
/// before the program said the link is connected.
pub const ZEXT_ERR_LINK_NOT_OPEN: ZResult = code(ResultKind::LinkNotOpen);

/// A call of the program's into its transport named a link that is closing or closed: the bytes
/// were not taken.
pub const ZEXT_ERR_LINK_CLOSED: ZResult = code(ResultKind::LinkClosed);

/// A call of the program's into its transport does not apply to the link's kind: bytes handed to a
/// listener, an accept on a link that is not one.
pub const ZEXT_ERR_LINK_KIND: ZResult = code(ResultKind::LinkKind);

/// A call of the program's into its transport handed bytes to a link that already queues its
/// bound (`APP_LINK_QUEUE_BYTES`) of bytes the session has not read: nothing was taken. The
/// program hands the same bytes in again after its `drained` call for the link.
pub const ZEXT_ERR_LINK_FULL: ZResult = code(ResultKind::LinkFull);

/// `z_open` was to join two groups on one port, or one group on two interfaces, over the
/// program's own transport, whose table does not say it hands each group datagram's destination
/// (`ZEXT_DATAGRAM_FACT_DESTINATION`) or, for the interfaces, the interface it arrived on
/// (`ZEXT_DATAGRAM_FACT_INTERFACE`): the session could not tell the groups' datagrams apart.
/// Refused at the later group's join, before it is joined.
pub const ZEXT_ERR_GROUP_DESTINATION_UNKNOWN: ZResult = code(ResultKind::GroupDestinationUnknown);

// -33 to -40: declarations a closed key set refuses.

/// A declaration the session's closed key set refused: the key is not one of the image's set.
/// Nothing was declared or told.
pub const ZEXT_ERR_KEY_OUTSIDE_SET: ZResult = code(ResultKind::KeyOutsideSet);

/// A declaration the session's closed key set refused: the key is one of the set, and the image
/// declares no entity of this kind on it. Nothing was declared or told.
pub const ZEXT_ERR_KEY_ROLE_UNDECLARED: ZResult = code(ResultKind::KeyRoleUndeclared);

// -41 to -48: a catalog message's payload.

/// A message payload's door (`zext_message_payload_*`) was given a field path that names no field
/// it addresses: not a path, a name the message has not, an index on a field that is not repeated,
/// a repeated field where an element is named or the other way round, a map or a group. Nothing
/// changed.
pub const ZEXT_ERR_PAYLOAD_PATH: ZResult = code(ResultKind::PayloadPath);

/// The value given to a field is not of its type, or the field's value was asked for as another.
pub const ZEXT_ERR_PAYLOAD_TYPE: ZResult = code(ResultKind::PayloadType);

/// The value does not fit its field (or what it was asked for as), or an index is past the end of
/// its list.
pub const ZEXT_ERR_PAYLOAD_RANGE: ZResult = code(ResultKind::PayloadRange);

/// The field is not set: one with presence, a field of a message that is not there, or a required
/// field of an encoding.
pub const ZEXT_ERR_PAYLOAD_ABSENT: ZResult = code(ResultKind::PayloadAbsent);

/// The bytes handed to the decoding door are not a message of the schema; the payload is as it
/// was.
pub const ZEXT_ERR_PAYLOAD_WIRE: ZResult = code(ResultKind::PayloadWire);

// -49 to -52: the library's log handed to the program.

/// A door of the library's log (`zext_log_set_callback`, `zext_log_set_level`) was called from
/// inside the program's sink, its `write` or its `drop`: nothing changed. The sink and the level
/// are changed between two deliveries only, so a record is never handed to a sink being replaced.
pub const ZEXT_ERR_LOG_REENTERED: ZResult = code(ResultKind::LogReentered);

// -53 to -56: a session's open, continued.

/// `zext_open_named` or `zext_open_from_named`: the config asks for a behaviour the program did not
/// name. Nothing was bound, dialled or joined.
#[cfg(feature = "open-named")]
pub const ZEXT_ERR_BEHAVIOUR_UNNAMED: ZResult = code(ResultKind::BehaviourUnnamed);

// -57 to -60: the process's instruments.

/// A door of the event log (`zext_event_*`) or of the clock registry (`zext_clock_*`) was called
/// before the process's instruments were opened: the program has made no first object
/// (`z_config_default`), which reserves the process's block and opens them. Nothing was written
/// or read.
pub const ZEXT_ERR_PROCESS_NOT_OPEN: ZResult = code(ResultKind::ProcessNotOpen);

/// A door of the event log or of the clock registry was called after `zext_object_pool_release`
/// gave the process's block back, and with it the instruments, and before a next first object
/// opened them again. Nothing was written or read.
pub const ZEXT_ERR_PROCESS_RELEASED: ZResult = code(ResultKind::ProcessReleased);

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use std::path::{Path, PathBuf};

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    fn pico_include() -> PathBuf {
        wz_codegen_build::data_dir("vendor/zenoh-pico/include/zenoh-pico")
    }

    fn crate_sources() -> PathBuf {
        wz_codegen_build::data_dir("crates/wz-capi-pico/src")
    }

    /// The identifier tokens of `text`, each with its byte offset.
    fn tokens(text: &str) -> Vec<(usize, &str)> {
        let mut out = Vec::new();
        let mut start = None;
        for (at, c) in text
            .char_indices()
            .chain(core::iter::once((text.len(), ' ')))
        {
            let word = c.is_ascii_alphanumeric() || c == '_';
            match (word, start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => {
                    out.push((from, &text[from..at]));
                    start = None;
                }
                _ => {}
            }
        }
        out
    }

    /// A C integer the way the headers write a code: `-75`, `(-75)`, `4`.
    fn int_of(text: &str) -> Option<i32> {
        text.trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim()
            .parse()
            .ok()
    }

    /// The enumerators of the `typedef enum { ... } name;` of a zenoh-pico header, each with the
    /// value it writes out.
    fn enumerators(header: &str, name: &str) -> BTreeMap<String, i32> {
        let mut out = BTreeMap::new();
        let mut rest = header;
        while let Some(at) = rest.find("typedef enum {") {
            let body = &rest[at + "typedef enum {".len()..];
            let end = body.find('}').expect("an enum's body ends");
            rest = &body[end..];
            if !rest[1..].trim_start().starts_with(&std::format!("{name};")) {
                continue;
            }
            for row in body[..end].split(',') {
                let row = row
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Some((name, value)) = row.split_once('=') {
                    if let Some(value) = int_of(value) {
                        out.insert(name.trim().to_string(), value);
                    }
                }
            }
        }
        out
    }

    /// zenoh-pico's result codes and key expression canon statuses, by name.
    fn pico_codes() -> BTreeMap<String, i32> {
        let mut out = enumerators(&read(&pico_include().join("utils/result.h")), "_z_res_t");
        out.extend(enumerators(
            &read(&pico_include().join("api/constants.h")),
            "zp_keyexpr_canon_status_t",
        ));
        assert!(
            out.get("Z_EINVAL") == Some(&-75),
            "zenoh-pico's result header was read"
        );
        assert!(
            out.get("Z_KEYEXPR_CANON_CONTAINS_UNBOUND_DOLLAR") == Some(&-8),
            "zenoh-pico's canon statuses were read"
        );
        out
    }

    /// The names a program may compare against: zenoh-pico's enumerators that are not reserved
    /// (a leading `_`), and every `ZEXT_ERR_*` of `zext/errors.h`.
    fn public_codes(
        pico: &BTreeMap<String, i32>,
        errors: &BTreeMap<String, i32>,
    ) -> BTreeMap<String, i32> {
        let mut out: BTreeMap<String, i32> = pico
            .iter()
            .filter(|(name, _)| !name.starts_with('_'))
            .map(|(name, value)| (name.clone(), *value))
            .collect();
        out.extend(errors.iter().map(|(name, value)| (name.clone(), *value)));
        out
    }

    /// `zext/errors.h`'s table: every `#define ZEXT_ERR_<NAME> (<value>)`.
    fn errors_table(header: &str) -> BTreeMap<String, i32> {
        let mut out = BTreeMap::new();
        for line in header.lines() {
            let Some(define) = line.trim_start().strip_prefix("#define ZEXT_ERR_") else {
                continue;
            };
            let name = define.split_whitespace().next().unwrap();
            let value = define[name.len()..].split("/*").next().unwrap();
            let value = int_of(value).unwrap_or_else(|| panic!("ZEXT_ERR_{name}: {value}"));
            assert!(
                out.insert(std::format!("ZEXT_ERR_{name}"), value).is_none(),
                "ZEXT_ERR_{name} is defined twice"
            );
        }
        out
    }

    /// Every `.rs` file under `dir`.
    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// The text of a source file before its test module: what the library is built from.
    fn library_part(source: &str) -> &str {
        source
            .find("#[cfg(test)]\nmod ")
            .map_or(source, |at| &source[..at])
    }

    /// `library` without the preset's table, whose rows are the numbers the codes are named by.
    fn without_table(library: &str) -> String {
        let Some(at) = library.find("\ncode_table! {\n") else {
            return library.to_string();
        };
        let end = library[at..]
            .find("\n}\n")
            .map_or(library.len(), |e| at + e);
        std::format!("{}{}", &library[..at], &library[end..])
    }

    /// `source` with each definition rustfmt wrapped after its `=` on one line again.
    fn joined(source: &str) -> String {
        source.replace("=\n    code(", "= code(")
    }

    /// The kind `text` names, `Kind)` as a code's definition writes it.
    fn kind_named(text: &str) -> ResultKind {
        let name = text.trim_end_matches(')');
        *ResultKind::ALL
            .iter()
            .find(|kind| std::format!("{kind:?}") == name)
            .unwrap_or_else(|| panic!("{name} is no kind"))
    }

    /// Every code the library's sources define, `const NAME: ZResult = <integer>;` or by its kind
    /// (`code(ResultKind::<Kind>)`, read in zenoh-pico's set), with the file.
    fn crate_codes() -> Vec<(String, String, i32)> {
        let mut files = Vec::new();
        rust_files(&crate_sources(), &mut files);
        let mut out = Vec::new();
        for path in files {
            let source = joined(&read(&path));
            for line in library_part(&source).lines() {
                let line = line
                    .trim_start()
                    .trim_start_matches("pub(crate) ")
                    .trim_start_matches("pub ");
                let Some(rest) = line.strip_prefix("const ") else {
                    continue;
                };
                let Some((name, rest)) = rest.split_once(": ZResult = ") else {
                    continue;
                };
                let rest = rest.strip_suffix(';').unwrap_or(rest);
                let value = match rest.strip_prefix("code(ResultKind::") {
                    Some(kind) => i32::from(code(kind_named(kind))),
                    None => {
                        let Some(value) = int_of(rest) else {
                            continue;
                        };
                        value
                    }
                };
                out.push((path.display().to_string(), name.to_string(), value));
            }
        }
        out
    }

    /// E1: every code the library defines has a name a program can spell, of the same value: its
    /// own in `zext/errors.h`, zenoh-pico's public one, or, for a code zenoh-pico names only as a
    /// reserved enumerator, a `ZEXT_ERR_*` alias in `zext/errors.h` of zenoh-pico's value. Turned
    /// red by a code constant added to the library without its name in `zext/errors.h`.
    #[test]
    fn every_code_has_a_public_name() {
        let pico = pico_codes();
        let errors = errors_table(&read(&crate::zext_headers::include().join("zext/errors.h")));
        let public = public_codes(&pico, &errors);
        let codes = crate_codes();
        assert!(
            codes.len() > 40,
            "the sources' codes were read: {}",
            codes.len()
        );
        for (file, name, value) in &codes {
            if let Some(own) = name.strip_prefix("ZEXT_ERR_") {
                assert_eq!(errors.get(name), Some(value), "{file}: ZEXT_ERR_{own}");
                continue;
            }
            let pico_value = pico
                .get(name)
                .or_else(|| pico.get(&std::format!("_{name}")));
            assert_eq!(
                pico_value,
                Some(value),
                "{file}: {name} transcribes zenoh-pico"
            );
            if !pico.contains_key(name) {
                let alias = name
                    .trim_start_matches("Z_ERR_")
                    .trim_start_matches("Z_RES_");
                let named = errors.get(&std::format!("ZEXT_ERR_{alias}")) == Some(value)
                    || public
                        .iter()
                        .any(|(n, v)| v == value && !n.starts_with("ZEXT_"));
                assert!(named, "{file}: {name} ({value}) has no public name");
            }
            assert!(
                public.values().any(|v| v == value),
                "{file}: {name} ({value})"
            );
        }
        for (name, value) in &errors {
            if *value < -64 {
                let reserved = std::format!("_Z_{}", name.trim_start_matches("ZEXT_"));
                assert_eq!(
                    pico.get(&reserved),
                    Some(value),
                    "{name} aliases {reserved}"
                );
            }
        }
    }

    /// E1: no door answers a number it has no name for. A negative integer written where a
    /// function that answers a code returns is refused; the library names it instead. Turned red
    /// by a `return -1;` in a door.
    #[test]
    fn no_door_answers_a_bare_number() {
        let mut files = Vec::new();
        rust_files(&crate_sources(), &mut files);
        let mut bare = Vec::new();
        for path in files {
            let source = read(&path);
            let library = &without_table(library_part(&source));
            let found = tokens(library);
            for (i, (at, word)) in found.iter().enumerate() {
                if !word.bytes().all(|b| b.is_ascii_digit()) || !library[..*at].ends_with('-') {
                    continue;
                }
                let before = library[..*at - 1].trim_end();
                let answered = ["return", "=>", "Err(", "Some(", "ok_or("]
                    .iter()
                    .any(|lead| before.ends_with(lead));
                if !answered {
                    continue;
                }
                // The signature of the function the number is in.
                let Some(fn_at) = found[..i].iter().rposition(|(_, w)| *w == "fn") else {
                    continue;
                };
                let signature_start = found[fn_at].0;
                let signature_end = library[signature_start..]
                    .find('{')
                    .map_or(library.len(), |e| signature_start + e);
                let signature = &library[signature_start..signature_end];
                if signature.contains("ZResult") || signature.contains("z_result_t") {
                    let line = library[..*at].lines().count();
                    bare.push(std::format!("{}:{line}", path.display()));
                }
            }
        }
        assert!(bare.is_empty(), "a code with no name: {bare:?}");
    }

    /// The table has a row for every kind, and every kind is one code's: a kind no constant
    /// names would be an answer a program has no name for. Turned red by a kind added to the
    /// port with no constant here, or by two constants of one kind.
    #[test]
    fn every_kind_is_one_codes() {
        let mut named: Vec<ResultKind> = Vec::new();
        let mut files = Vec::new();
        rust_files(&crate_sources(), &mut files);
        for path in files {
            let source = joined(&read(&path));
            for line in library_part(&source).lines() {
                if let Some((_, rest)) = line.split_once(": ZResult = code(ResultKind::") {
                    let kind = kind_named(rest.trim_end_matches(';'));
                    assert!(!named.contains(&kind), "{kind:?} is two codes");
                    named.push(kind);
                }
            }
        }
        for kind in ResultKind::ALL {
            assert!(named.contains(kind), "{kind:?} is no code's");
        }
    }

    /// E3: one table, under no condition, in bands. `zext/errors.h` has no `#if` but its include
    /// guard; the bands its opening table states fill -64 to -9 with no gap and no overlap, and each
    /// section's header is one of them; each own code (above zenoh-pico's -65) lies inside its
    /// section's band, or from 64 up, and no two codes share a value. Turned red by a code guarded
    /// by a feature or written in another domain's band, and by a band moved in the table or in a
    /// section's header alone.
    #[test]
    fn the_table_is_one_and_its_bands_hold() {
        let header = read(&crate::zext_headers::include().join("zext/errors.h"));
        let conditions: Vec<&str> = header
            .lines()
            .map(str::trim_start)
            .filter(|l| l.starts_with("#if") || l.starts_with("#elif"))
            .collect();
        assert_eq!(conditions, ["#ifndef INCLUDE_ZEXT_ERRORS_H"]);
        let range_of = |text: &str| {
            let (high, low) = text.split_once(" to ")?;
            Some((int_of(low)?, int_of(high)?))
        };
        let mut stated: Vec<(i32, i32)> = header
            .lines()
            .filter_map(|l| range_of(l.strip_prefix(" *")?.trim_start().split("   ").next()?))
            .filter(|(low, _)| *low < -8)
            .collect();
        stated.sort_unstable();
        assert_eq!(stated.first().map(|(low, _)| *low), Some(-64), "{stated:?}");
        assert_eq!(stated.last().map(|(_, high)| *high), Some(-9), "{stated:?}");
        for next in stated.windows(2) {
            assert_eq!(next[0].1 + 1, next[1].0, "{next:?}: a gap or an overlap");
        }
        let mut band: Option<(i32, i32)> = None;
        let mut bands = Vec::new();
        let mut values = BTreeMap::new();
        for line in header.lines() {
            if let Some(title) = line.strip_prefix("/* ---- ") {
                band = title.split_once(':').and_then(|(range, _)| range_of(range));
                if let Some(section) = band {
                    assert!(stated.contains(&section), "{line} is no band of the table");
                    assert!(!bands.contains(&section), "{line} heads a band twice");
                    bands.push(section);
                }
                continue;
            }
            let Some(define) = line.trim_start().strip_prefix("#define ZEXT_ERR_") else {
                continue;
            };
            let name = define.split_whitespace().next().unwrap();
            let value = int_of(define[name.len()..].split("/*").next().unwrap()).unwrap();
            if let Some(other) = values.insert(value, name.to_string()) {
                panic!("ZEXT_ERR_{name} and ZEXT_ERR_{other} are both {value}");
            }
            assert!(!(0..64).contains(&value), "ZEXT_ERR_{name} ({value})");
            if (-64..0).contains(&value) {
                let (low, high) = band.unwrap_or_else(|| panic!("ZEXT_ERR_{name} is in no band"));
                assert!(
                    low <= value && value <= high,
                    "ZEXT_ERR_{name} ({value}) is out of its band"
                );
            }
        }
        assert!(bands.len() >= 5, "the bands were read: {bands:?}");
        for own in [
            ZEXT_ERR_POLICY_OFF,
            ZEXT_ERR_NOT_FOUND,
            ZEXT_ERR_BUSY,
            ZEXT_ERR_SEND_NOT_TOLD,
            ZEXT_ERR_SEND_LOST,
            ZEXT_ERR_SEND_NOT_YET,
            ZEXT_ERR_KEY_ROLE_UNDECLARED,
            ZEXT_ERR_PROCESS_NOT_OPEN,
            ZEXT_ERR_PROCESS_RELEASED,
        ] {
            assert!((-64..=-9).contains(&own), "{own}");
        }
    }

    /// E1: every code a door's text names is defined: in
    /// `zext/errors.h`, or by zenoh-pico's public header; a family named by its prefix (`ZEXT_ERR_LINK_*`) has a member. zenoh-pico's
    /// reserved spelling (`_Z_ERR_*`) is `zext/errors.h`'s alone, which says what each alias
    /// stands for. Turned red by a header that names a code the table does not define.
    #[test]
    fn the_codes_the_documentation_names_are_defined() {
        let pico = pico_codes();
        let errors = errors_table(&read(&crate::zext_headers::include().join("zext/errors.h")));
        let public = public_codes(&pico, &errors);
        let mut texts = std::vec![crate::zext_headers::include().join("zext.h")];
        for entry in std::fs::read_dir(crate::zext_headers::include().join("zext")).unwrap() {
            texts.push(entry.unwrap().path());
        }
        let mut named = 0;
        for path in &texts {
            let text = read(path);
            let errors_h = path.ends_with("zext/errors.h");
            for (_, word) in tokens(&text) {
                let code = word.starts_with("ZEXT_ERR_")
                    || word.starts_with("Z_ERR_")
                    || word.starts_with("_Z_ERR_")
                    || word.starts_with("Z_CHANNEL_")
                    || word == "Z_OK"
                    || (word.starts_with("Z_E") && !word[2..].contains('_'));
                if !code {
                    continue;
                }
                named += 1;
                let known = if word.starts_with("_Z_") {
                    assert!(errors_h, "{}: {word} is a reserved name", path.display());
                    &pico
                } else {
                    &public
                };
                if word.ends_with('_') {
                    assert!(
                        known.keys().any(|n| n.starts_with(word)),
                        "{}: {word}* names no code",
                        path.display()
                    );
                } else {
                    assert!(
                        known.contains_key(word),
                        "{}: {word} is not defined",
                        path.display()
                    );
                }
            }
        }
        assert!(named > 300, "the headers' codes were read: {named}");
    }
}
