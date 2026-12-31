// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Every constant `wz_capi_c.h` states, held to the one the library answers with: a program compares
//! what a door gave it with the header's number, which nothing else ties to the library's.

/// A constant of the library: its value and its bytes, or nothing in a build without its module.
type Held = Option<(i64, usize)>;

/// Each name of the header beside the library's own constant, by module.
macro_rules! held {
    ($([$when:meta] $module:ident { $($name:ident = $own:ident,)* })*) => {{
        let mut rows: Vec<(&'static str, Held)> = Vec::new();
        $(
            #[cfg($when)]
            rows.extend([$((
                stringify!($name),
                Some((
                    crate::$module::$own as i64,
                    core::mem::size_of_val(&crate::$module::$own),
                )),
            )),*]);
            #[cfg(not($when))]
            rows.extend([$((stringify!($name), None)),*]);
        )*
        rows
    }};
}

fn library() -> Vec<(&'static str, Held)> {
    held! {
        [feature = "app-transport"] app_transport {
            WZ_CAPI_C_LINK_STREAM_DIAL = WZ_CAPI_C_LINK_STREAM_DIAL,
            WZ_CAPI_C_LINK_STREAM_LISTEN = WZ_CAPI_C_LINK_STREAM_LISTEN,
            WZ_CAPI_C_LINK_DATAGRAM = WZ_CAPI_C_LINK_DATAGRAM,
            WZ_CAPI_C_LINK_GROUP = WZ_CAPI_C_LINK_GROUP,
            WZ_CAPI_C_LINK_DATAGRAM_LISTEN = WZ_CAPI_C_LINK_DATAGRAM_LISTEN,
            WZ_CAPI_C_LINK_OK = WZ_CAPI_C_LINK_OK,
            WZ_CAPI_C_LINK_WOULD_BLOCK = WZ_CAPI_C_LINK_WOULD_BLOCK,
            WZ_CAPI_C_LINK_CLOSED = WZ_CAPI_C_LINK_CLOSED,
            WZ_CAPI_C_LINK_FAILED = WZ_CAPI_C_LINK_FAILED,
            WZ_CAPI_C_LINK_EVENT_CONNECTED = WZ_CAPI_C_LINK_EVENT_CONNECTED,
            WZ_CAPI_C_LINK_EVENT_WRITABLE = WZ_CAPI_C_LINK_EVENT_WRITABLE,
            WZ_CAPI_C_DATAGRAM_FACT_DESTINATION = WZ_CAPI_C_DATAGRAM_FACT_DESTINATION,
            WZ_CAPI_C_DATAGRAM_FACT_INTERFACE = WZ_CAPI_C_DATAGRAM_FACT_INTERFACE,
            WZ_CAPI_C_LINK_CAUSE_UNSTATED = WZ_CAPI_C_LINK_CAUSE_UNSTATED,
            WZ_CAPI_C_LINK_CAUSE_REFUSED = WZ_CAPI_C_LINK_CAUSE_REFUSED,
            WZ_CAPI_C_LINK_CAUSE_RESET = WZ_CAPI_C_LINK_CAUSE_RESET,
            WZ_CAPI_C_LINK_CAUSE_TIMEOUT = WZ_CAPI_C_LINK_CAUSE_TIMEOUT,
            WZ_CAPI_C_LINK_CAUSE_UNREACHABLE = WZ_CAPI_C_LINK_CAUSE_UNREACHABLE,
            WZ_CAPI_C_LINK_CAUSE_CLOSED_BY_PEER = WZ_CAPI_C_LINK_CAUSE_CLOSED_BY_PEER,
            WZ_CAPI_C_LINK_CAUSE_NAME_NOT_FOUND = WZ_CAPI_C_LINK_CAUSE_NAME_NOT_FOUND,
            WZ_CAPI_C_LINK_CAUSE_SECURE = WZ_CAPI_C_LINK_CAUSE_SECURE,
            WZ_CAPI_C_LINK_CAUSE_NO_SOCKET = WZ_CAPI_C_LINK_CAUSE_NO_SOCKET,
            WZ_CAPI_C_LINK_CAUSE_OTHER = WZ_CAPI_C_LINK_CAUSE_OTHER,
        }
        [feature = "clock-source"] clock_source {
            WZ_CAPI_C_CLOCK_SYNC_ACQUIRED = WZ_CAPI_C_CLOCK_SYNC_ACQUIRED,
            WZ_CAPI_C_CLOCK_SYNC_LOST = WZ_CAPI_C_CLOCK_SYNC_LOST,
            WZ_CAPI_C_CLOCK_HOLDOVER_EXPIRED = WZ_CAPI_C_CLOCK_HOLDOVER_EXPIRED,
        }
        [feature = "config-surface"] config_surface {
            WZ_CAPI_C_CONFIG_HONOURED = WZ_CAPI_C_CONFIG_HONOURED,
            WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED = WZ_CAPI_C_CONFIG_DECLARED_UNHONOURED,
            WZ_CAPI_C_CONFIG_UNKNOWN = WZ_CAPI_C_CONFIG_UNKNOWN,
            WZ_CAPI_C_CONFIG_NOT_IN_BUILD = WZ_CAPI_C_CONFIG_NOT_IN_BUILD,
        }
        [feature = "config-drive"] drive_mode {
            WZ_CAPI_C_DRIVE_LIBRARY = WZ_CAPI_C_DRIVE_LIBRARY,
            WZ_CAPI_C_DRIVE_APPLICATION = WZ_CAPI_C_DRIVE_APPLICATION,
        }
        [feature = "e2e-sender"] e2e_sender {
            WZ_CAPI_C_E2E_ROLLOVER_REFUSE = WZ_CAPI_C_E2E_ROLLOVER_REFUSE,
            WZ_CAPI_C_E2E_ROLLOVER_WRAP = WZ_CAPI_C_E2E_ROLLOVER_WRAP,
        }
        [feature = "event-ring"] event_log {
            WZ_CAPI_C_EVENT_RECORD = WZ_CAPI_C_EVENT_RECORD,
            WZ_CAPI_C_EVENT_EMPTY = WZ_CAPI_C_EVENT_EMPTY,
            WZ_CAPI_C_EVENT_LOST = WZ_CAPI_C_EVENT_LOST,
            WZ_CAPI_C_EVENT_LEVEL_LIBRARY = WZ_CAPI_C_EVENT_LEVEL_LIBRARY,
            WZ_CAPI_C_EVENT_SOURCE_LIBRARY = WZ_CAPI_C_EVENT_SOURCE_LIBRARY,
            WZ_CAPI_C_EVENT_SOURCE_SUPERVISION_EXPIRED = WZ_CAPI_C_EVENT_SOURCE_SUPERVISION_EXPIRED,
        }
        [all(feature = "group", not(feature = "zenoh-c-no-unstable-api"))] group {
            WZ_CAPI_C_MEMBER_LIVELINESS_AUTO = WZ_CAPI_C_MEMBER_LIVELINESS_AUTO,
            WZ_CAPI_C_MEMBER_LIVELINESS_MANUAL = WZ_CAPI_C_MEMBER_LIVELINESS_MANUAL,
            WZ_CAPI_C_GROUP_EVENT_KIND_JOIN = WZ_CAPI_C_GROUP_EVENT_KIND_JOIN,
            WZ_CAPI_C_GROUP_EVENT_KIND_LEAVE = WZ_CAPI_C_GROUP_EVENT_KIND_LEAVE,
            WZ_CAPI_C_GROUP_EVENT_KIND_LEASE_EXPIRED = WZ_CAPI_C_GROUP_EVENT_KIND_LEASE_EXPIRED,
            WZ_CAPI_C_GROUP_EVENT_KIND_NEW_LEADER = WZ_CAPI_C_GROUP_EVENT_KIND_NEW_LEADER,
        }
        [feature = "identity-make"] identity {
            WZ_CAPI_C_IDENTITY_ZID_MAX = WZ_CAPI_C_IDENTITY_ZID_MAX,
        }
        [feature = "lifecycle-doors"] lifecycle {
            WZ_CAPI_C_LIFECYCLE_KEY_MAX = WZ_CAPI_C_LIFECYCLE_KEY_MAX,
            WZ_CAPI_C_LIFECYCLE_UNREADABLE = WZ_CAPI_C_LIFECYCLE_UNREADABLE,
            WZ_CAPI_C_LIFECYCLE_VERDICT = WZ_CAPI_C_LIFECYCLE_VERDICT,
            WZ_CAPI_C_LIFECYCLE_WHOAMI = WZ_CAPI_C_LIFECYCLE_WHOAMI,
            WZ_CAPI_C_LIFECYCLE_ERROR = WZ_CAPI_C_LIFECYCLE_ERROR,
        }
        [feature = "rx-callback-offload"] offload {
            WZ_CAPI_C_OVERLOAD_BUILD = WZ_CAPI_C_OVERLOAD_BUILD,
            WZ_CAPI_C_OVERLOAD_BLOCK = WZ_CAPI_C_OVERLOAD_BLOCK,
            WZ_CAPI_C_OVERLOAD_REJECT = WZ_CAPI_C_OVERLOAD_REJECT,
            WZ_CAPI_C_OVERLOAD_KEEP_LATEST = WZ_CAPI_C_OVERLOAD_KEEP_LATEST,
        }
        [all()] result {
            WZ_CAPI_C_E_VALUE_TOO_LARGE = WZ_CAPI_C_E_VALUE_TOO_LARGE,
            WZ_CAPI_C_E_FULL = WZ_CAPI_C_E_FULL,
            WZ_CAPI_C_E_NOT_OPEN = WZ_CAPI_C_E_NOT_OPEN,
            WZ_CAPI_C_E_RELEASED = WZ_CAPI_C_E_RELEASED,
            WZ_CAPI_C_E_POLICY_OFF = WZ_CAPI_C_E_POLICY_OFF,
            WZ_CAPI_C_E_UNSUPPORTED = WZ_CAPI_C_E_UNSUPPORTED,
            WZ_CAPI_C_E_LINK_UNKNOWN = WZ_CAPI_C_E_LINK_UNKNOWN,
            WZ_CAPI_C_E_LINK_NOT_OPEN = WZ_CAPI_C_E_LINK_NOT_OPEN,
            WZ_CAPI_C_E_LINK_CLOSED = WZ_CAPI_C_E_LINK_CLOSED,
            WZ_CAPI_C_E_LINK_KIND = WZ_CAPI_C_E_LINK_KIND,
            WZ_CAPI_C_E_LINK_FULL = WZ_CAPI_C_E_LINK_FULL,
            WZ_CAPI_C_E_READ_TASK_RUNS = WZ_CAPI_C_E_READ_TASK_RUNS,
            WZ_CAPI_C_E_NOT_DRIVE_THREAD = WZ_CAPI_C_E_NOT_DRIVE_THREAD,
            WZ_CAPI_C_E_STEP_REENTERED = WZ_CAPI_C_E_STEP_REENTERED,
            WZ_CAPI_C_E_NOT_FOUND = WZ_CAPI_C_E_NOT_FOUND,
        }
        [feature = "segment-sender"] segment_sender {
            WZ_CAPI_C_SEGMENT_ROLLOVER_REFUSE = WZ_CAPI_C_SEGMENT_ROLLOVER_REFUSE,
            WZ_CAPI_C_SEGMENT_ROLLOVER_RESTART = WZ_CAPI_C_SEGMENT_ROLLOVER_RESTART,
        }
        [feature = "resource-snapshot"] snapshot {
            WZ_CAPI_C_SNAPSHOT_HAS_CPU = WZ_CAPI_C_SNAPSHOT_HAS_CPU,
            WZ_CAPI_C_SNAPSHOT_HAS_HEAP = WZ_CAPI_C_SNAPSHOT_HAS_HEAP,
            WZ_CAPI_C_SNAPSHOT_HAS_TASKS = WZ_CAPI_C_SNAPSHOT_HAS_TASKS,
        }
        [feature = "supervision"] supervision {
            WZ_CAPI_C_SUPERVISION_DISARMED = WZ_CAPI_C_SUPERVISION_DISARMED,
            WZ_CAPI_C_SUPERVISION_ARMED = WZ_CAPI_C_SUPERVISION_ARMED,
            WZ_CAPI_C_SUPERVISION_EXPIRING = WZ_CAPI_C_SUPERVISION_EXPIRING,
            WZ_CAPI_C_SUPERVISION_EXPIRED = WZ_CAPI_C_SUPERVISION_EXPIRED,
            WZ_CAPI_C_SUPERVISION_NO_SUCH_CHECKPOINT = WZ_CAPI_C_SUPERVISION_NO_SUCH_CHECKPOINT,
        }
        [feature = "transfer-endpoint"] transfer_endpoint {
            WZ_CAPI_C_TRANSFER_CLASS_OFFER = ZEXT_TRANSFER_CLASS_OFFER,
            WZ_CAPI_C_TRANSFER_CLASS_ANSWER = ZEXT_TRANSFER_CLASS_ANSWER,
            WZ_CAPI_C_TRANSFER_CLASS_PIECE = ZEXT_TRANSFER_CLASS_PIECE,
            WZ_CAPI_C_TRANSFER_CLASS_END = ZEXT_TRANSFER_CLASS_END,
            WZ_CAPI_C_TRANSFER_CLASS_END_ANSWER = ZEXT_TRANSFER_CLASS_END_ANSWER,
            WZ_CAPI_C_TRANSFER_CLASS_ABORT = ZEXT_TRANSFER_CLASS_ABORT,
            WZ_CAPI_C_TRANSFER_CLASS_ABORT_ANSWER = ZEXT_TRANSFER_CLASS_ABORT_ANSWER,
            WZ_CAPI_C_TRANSFER_TO_KEY = ZEXT_TRANSFER_TO_KEY,
            WZ_CAPI_C_TRANSFER_TO_NODE = ZEXT_TRANSFER_TO_NODE,
            WZ_CAPI_C_TRANSFER_PUT_SENT = ZEXT_TRANSFER_PUT_SENT,
            WZ_CAPI_C_TRANSFER_PUT_UNREACHABLE = ZEXT_TRANSFER_PUT_UNREACHABLE,
            WZ_CAPI_C_TRANSFER_PUT_LATER = ZEXT_TRANSFER_PUT_LATER,
            WZ_CAPI_C_TRANSFER_EVENT_NONE = ZEXT_TRANSFER_EVENT_NONE,
            WZ_CAPI_C_TRANSFER_EVENT_RECEIVED = ZEXT_TRANSFER_EVENT_RECEIVED,
            WZ_CAPI_C_TRANSFER_EVENT_FAILED = ZEXT_TRANSFER_EVENT_FAILED,
            WZ_CAPI_C_TRANSFER_EVENT_RECEIVER_ENDED = ZEXT_TRANSFER_EVENT_RECEIVER_ENDED,
            WZ_CAPI_C_TRANSFER_EVENT_OVER = ZEXT_TRANSFER_EVENT_OVER,
            WZ_CAPI_C_TRANSFER_EVENT_OFFERED = ZEXT_TRANSFER_EVENT_OFFERED,
            WZ_CAPI_C_TRANSFER_END_RELEASED = ZEXT_TRANSFER_END_RELEASED,
            WZ_CAPI_C_TRANSFER_END_SENT = ZEXT_TRANSFER_END_SENT,
            WZ_CAPI_C_TRANSFER_END_UNCONFIRMED = ZEXT_TRANSFER_END_UNCONFIRMED,
            WZ_CAPI_C_TRANSFER_END_REFUSED = ZEXT_TRANSFER_END_REFUSED,
            WZ_CAPI_C_TRANSFER_END_UNANSWERED = ZEXT_TRANSFER_END_UNANSWERED,
            WZ_CAPI_C_TRANSFER_END_ABORTED = ZEXT_TRANSFER_END_ABORTED,
            WZ_CAPI_C_TRANSFER_END_GONE = ZEXT_TRANSFER_END_GONE,
            WZ_CAPI_C_TRANSFER_END_CANCELLED = ZEXT_TRANSFER_END_CANCELLED,
            WZ_CAPI_C_TRANSFER_END_STALLED = ZEXT_TRANSFER_END_STALLED,
            WZ_CAPI_C_TRANSFER_ANSWER_NONE = ZEXT_TRANSFER_ANSWER_NONE,
            WZ_CAPI_C_TRANSFER_ANSWER_ACCEPTED = ZEXT_TRANSFER_ANSWER_ACCEPTED,
            WZ_CAPI_C_TRANSFER_ANSWER_NO_ROOM = ZEXT_TRANSFER_ANSWER_NO_ROOM,
            WZ_CAPI_C_TRANSFER_ANSWER_BUSY = ZEXT_TRANSFER_ANSWER_BUSY,
            WZ_CAPI_C_TRANSFER_ANSWER_UNSUPPORTED = ZEXT_TRANSFER_ANSWER_UNSUPPORTED,
            WZ_CAPI_C_TRANSFER_ANSWER_INVALID_SIZE = ZEXT_TRANSFER_ANSWER_INVALID_SIZE,
            WZ_CAPI_C_TRANSFER_ANSWER_INVALID_PARAMETER = ZEXT_TRANSFER_ANSWER_INVALID_PARAMETER,
            WZ_CAPI_C_TRANSFER_ANSWER_NOT_HELD = ZEXT_TRANSFER_ANSWER_NOT_HELD,
            WZ_CAPI_C_TRANSFER_FAILURE_BROKEN = ZEXT_TRANSFER_FAILURE_BROKEN,
            WZ_CAPI_C_TRANSFER_FAILURE_INCOMPLETE = ZEXT_TRANSFER_FAILURE_INCOMPLETE,
            WZ_CAPI_C_TRANSFER_FAILURE_ABORTED = ZEXT_TRANSFER_FAILURE_ABORTED,
            WZ_CAPI_C_TRANSFER_FAILURE_LEASE = ZEXT_TRANSFER_FAILURE_LEASE,
            WZ_CAPI_C_TRANSFER_FAILURE_CANCELLED = ZEXT_TRANSFER_FAILURE_CANCELLED,
            WZ_CAPI_C_TRANSFER_FAILURE_VERSION = ZEXT_TRANSFER_FAILURE_VERSION,
            WZ_CAPI_C_TRANSFER_FAILURE_GONE = ZEXT_TRANSFER_FAILURE_GONE,
            WZ_CAPI_C_TRANSFER_FAILURE_REJECTED = ZEXT_TRANSFER_FAILURE_REJECTED,
            WZ_CAPI_C_TRANSFER_ABORT_REASON_NONE = ZEXT_TRANSFER_ABORT_REASON_NONE,
            WZ_CAPI_C_TRANSFER_ABORT_REASON_BROKEN = ZEXT_TRANSFER_ABORT_REASON_BROKEN,
            WZ_CAPI_C_TRANSFER_ABORT_REASON_LEASE = ZEXT_TRANSFER_ABORT_REASON_LEASE,
            WZ_CAPI_C_TRANSFER_ABORT_REASON_GONE = ZEXT_TRANSFER_ABORT_REASON_GONE,
            WZ_CAPI_C_TRANSFER_ABORT_REASON_STATED = ZEXT_TRANSFER_ABORT_REASON_STATED,
            WZ_CAPI_C_TRANSFER_HAS_SENDER = ZEXT_TRANSFER_HAS_SENDER,
            WZ_CAPI_C_TRANSFER_HAS_TARGET = ZEXT_TRANSFER_HAS_TARGET,
            WZ_CAPI_C_TRANSFER_HAS_TOTAL = ZEXT_TRANSFER_HAS_TOTAL,
            WZ_CAPI_C_TRANSFER_HAS_REASON = ZEXT_TRANSFER_HAS_REASON,
            WZ_CAPI_C_TRANSFER_HAS_RESULT = ZEXT_TRANSFER_HAS_RESULT,
            WZ_CAPI_C_TRANSFER_HAS_KEY = ZEXT_TRANSFER_HAS_KEY,
        }
    }
}

/// The bytes of a type the header names, through its own `typedef`s.
fn width(header: &str, name: &str) -> usize {
    match name {
        "uint8_t" | "int8_t" => 1,
        "uint16_t" => 2,
        "uint32_t" | "int32_t" => 4,
        _ => {
            let end = format!(" {name};");
            let of = header
                .lines()
                .filter_map(|line| line.strip_prefix("typedef ")?.strip_suffix(end.as_str()))
                .next()
                .unwrap_or_else(|| panic!("{name} is no scalar the header names"));
            width(header, of)
        }
    }
}

/// A `#define` as the header writes it: `N`, `(-N)` or `((type)N)`, and the type it is given.
fn read(value: &str) -> (i64, Option<&str>) {
    let (number, named) = match value.strip_prefix("((") {
        Some(cast) => {
            let (named, number) = cast.split_once(')').expect("a cast");
            (number, Some(named))
        }
        None => (value.trim_start_matches('('), None),
    };
    let number = number
        .split([')', ' '])
        .next()
        .expect("split gives one at least");
    let read = match number.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16),
        None => number.parse(),
    };
    (
        read.unwrap_or_else(|_| panic!("{value} is no number")),
        named,
    )
}

/// The header's constants are the library's, number for number, and a constant of a family has the
/// family's type at the library's width. Turned red by a number changed on one side alone, by a
/// constant added to the header with no row here, and by a type of another width.
#[test]
fn each_constant_of_the_header_is_the_librarys() {
    const HEADER: &str = include_str!("../include/wz_capi_c.h");
    let mut held = library();
    for line in HEADER.lines() {
        let Some((name, value)) = line
            .strip_prefix("#define ")
            .and_then(|define| define.split_once(' '))
        else {
            continue;
        };
        let at = held
            .iter()
            .position(|(own, _)| *own == name)
            .unwrap_or_else(|| panic!("{name} is held to nothing of the library"));
        let (_, own) = held.swap_remove(at);
        let (number, named) = read(value.trim_start());
        let Some((own, bytes)) = own else {
            continue;
        };
        assert_eq!(number, own, "{name}");
        if let Some(named) = named {
            assert_eq!(width(HEADER, named), bytes, "{name} is a {named}");
        }
    }
    assert!(held.is_empty(), "the header does not state {held:?}");
}
