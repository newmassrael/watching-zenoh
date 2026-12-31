// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A live publisher's settings, read and changed, and the encoding it was declared with, read as
//! its parts: the doors `zext_publisher_get_settings`, `zext_publisher_set_settings` and
//! `zext_publisher_get_encoding` of the `publisher-settings` capability
//! (`docs/design/zext-publication-options.md`, section 2).
//!
//! zenoh-pico keeps what `z_declare_publisher` stored and has no door that reads it back or
//! changes it. Here the settings are the publisher's own word (`PublisherBits`), read whole by
//! each write with no lock and stored whole by a change, so a write is sent wholly with the
//! settings before a change or wholly with those after it; the retry, which the word has no bits
//! for, lies in a record read and changed with the word (`crate::publisher_record`). The
//! destination is one of them: a
//! change of it is told to the publisher's write filter, whose status and matching listeners count
//! by it from then on, and a write in flight is judged by the destination it read
//! (`docs/design/zext-publication-options.md`, section 2). The node a publisher was declared for
//! is no setting and moves with no change.

use crate::encoding::Split;
use crate::encoding_parts::{parts_of, zext_encoding_parts_t};
use crate::locality::z_locality_t;
use crate::publication::{zext_qos_stated_t, zext_retry_t, QosBytes, QOS_KNOWN};
use crate::pubsub::{publisher_on, z_loaned_publisher_t, LiveSettings, QosLevels};
use crate::result::{ZResult, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_OK};
use crate::sized::Out;
use wz_session_core::locality::Locality;
use wz_session_core::qos::CongestionControl;
use wz_session_core::reliability::Reliability;

/// The `allowed_destination` member is stated.
pub const ZEXT_QOS_DESTINATION: zext_qos_stated_t = 1 << 4;

/// The `is_timestamped` member is stated.
pub const ZEXT_QOS_TIMESTAMP: zext_qos_stated_t = 1 << 5;

/// The `retry` member is stated, in a build with the `publish-retry` capability.
pub const ZEXT_QOS_RETRY: zext_qos_stated_t = 1 << 6;

/// The `is_matching` member is stated.
pub const ZEXT_QOS_MATCHING: zext_qos_stated_t = 1 << 7;

/// Every bit of `stated` this library has a member for.
const SETTINGS_KNOWN: u32 = QOS_KNOWN
    | ZEXT_QOS_DESTINATION
    | ZEXT_QOS_TIMESTAMP
    | ZEXT_QOS_MATCHING
    | if cfg!(feature = "publish-retry") {
        ZEXT_QOS_RETRY
    } else {
        0
    };

/// A publisher's settings, as `zext_publisher_get_settings` writes them and
/// `zext_publisher_set_settings` reads them, in a struct the program sized (`crate::sized`,
/// `crate::sized_in`). The members are bytes holding the values of zenoh-pico's enums, as wide on
/// every target, and `is_express`, `is_timestamped` and `is_matching` are bytes, since a byte of a program's
/// `bool` that is neither 0 nor 1 is no Rust `bool`. `reserved` is zero; it keeps the struct free of padding on every
/// target, so a member a later library adds lies past the bytes of this one.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_publisher_settings_t {
    /// The bytes of the struct the program was compiled with; the read sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The `ZEXT_QOS_*` bits of the members below that are stated: all of them as read, those to
    /// change as handed to the change.
    pub stated: zext_qos_stated_t,
    /// A `z_congestion_control_t` value.
    pub congestion_control: u8,
    /// A `z_priority_t` value.
    pub priority: u8,
    /// A `z_reliability_t` value.
    pub reliability: u8,
    /// Whether the writes are express; not zero is true.
    pub is_express: u8,
    /// A `z_locality_t` value: where the publisher's writes may go.
    pub allowed_destination: u8,
    /// Zero.
    pub reserved: [u8; 7],
    /// Whether each write carries the session's time; not zero is true. A program whose struct
    /// ends before this is told nothing of it. Where the session's `entity-timestamp-opt-in` is
    /// `on`, a write that states a time of its own is taken only of a publisher that has it set.
    pub is_timestamped: u8,
    /// Whether a matching listener may be declared on the publisher; not zero is true, as a
    /// publisher is declared. It is where an earlier revision of the struct has a reserved byte,
    /// which `stated` names to no program that knows no such member.
    pub is_matching: u8,
    /// Zero.
    pub reserved_end: [u8; 6],
    /// The retry of each write for links with no room; no attempts for none, as in every build
    /// without `publish-retry`. A program whose struct ends before this is told nothing of it.
    pub retry: zext_retry_t,
}

/// The bytes of a struct that holds `is_timestamped` and `is_matching`.
const HOLDS_FLAGS: usize = core::mem::offset_of!(zext_publisher_settings_t, is_matching) + 1;

/// The bytes of a struct that holds `retry`.
const HOLDS_RETRY: usize =
    core::mem::offset_of!(zext_publisher_settings_t, retry) + core::mem::size_of::<zext_retry_t>();

/// The members of `stated` a struct of `bytes` bytes holds none of.
const fn past(bytes: usize) -> u32 {
    (if bytes < HOLDS_FLAGS {
        ZEXT_QOS_TIMESTAMP | ZEXT_QOS_MATCHING
    } else {
        0
    }) | (if bytes < HOLDS_RETRY {
        ZEXT_QOS_RETRY
    } else {
        0
    })
}

/// What a publisher was declared with that no change moves and a change is judged by.
#[derive(Clone, Copy, Debug)]
struct Fixed {
    /// Whether every write of it is addressed to one node.
    addressed: bool,
    /// Whether its session lets a publish state a retry.
    #[cfg(feature = "publish-retry")]
    admits_retry: bool,
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
crate::sized::sized_out!(unsafe zext_publisher_settings_t as zext_publisher_settings_written);

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: nothing
// stated.
crate::sized_in::sized_in!(unsafe zext_publisher_settings_t, reserved: [reserved, reserved_end]);

/// The settings `live` is, every member stated. The bytes are zenoh-pico's values: a
/// congestion control of `Z_CONGESTION_CONTROL_DROP` (0) or `Z_CONGESTION_CONTROL_BLOCK` (1), or
/// zenoh's block-first (2), which no pico publisher is declared or changed with; a priority's wire
/// value, which pico's `z_priority_t` is; `Z_RELIABILITY_RELIABLE` (0) or
/// `Z_RELIABILITY_BEST_EFFORT` (1), the inverse of wz's order; and a locality, whose values pico's
/// agree with.
fn settings_of(live: LiveSettings) -> zext_publisher_settings_t {
    let LiveSettings {
        levels,
        timestamps,
        matching,
        retry,
    } = live;
    zext_publisher_settings_t {
        struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
        stated: SETTINGS_KNOWN,
        congestion_control: match levels.congestion_control {
            CongestionControl::Drop => 0,
            CongestionControl::Block => 1,
            CongestionControl::BlockFirst => 2,
        },
        priority: levels.priority.wire_byte(),
        reliability: match levels.reliability {
            Reliability::Reliable => 0,
            Reliability::BestEffort => 1,
        },
        is_express: u8::from(levels.is_express),
        allowed_destination: levels.destination as u8,
        reserved: [0; 7],
        is_timestamped: u8::from(timestamps),
        is_matching: u8::from(matching),
        reserved_end: [0; 6],
        retry,
    }
}

/// What `settings` make of `live`, what a publisher sends its writes with: the members they state
/// laid over it, or the code they answer. `ZEXT_ERR_UNSUPPORTED` for a bit of `stated` this
/// library has no member for, a reserved byte that is not zero, or a destination of the session's
/// own subscribers alone in a build that delivers to none (`local-subscriber`), where one that
/// admits them beside the peers is the peers alone; `Z_EINVAL` for a value a member's zenoh-pico
/// enum does not name, for a destination that admits the session's own subscribers on a publisher
/// addressed to one node, whose writes reach no entity of the session, and for a member the struct
/// ends before; and for a retry of any attempts, as a write's own is admitted
/// (`crate::publish_retry`), `ZEXT_ERR_POLICY_OFF` where the publisher's session lets none be
/// stated and `ZEXT_ERR_UNSUPPORTED` where the engine carries none out.
fn changed(
    settings: &zext_publisher_settings_t,
    live: LiveSettings,
    fixed: Fixed,
) -> Result<LiveSettings, ZResult> {
    if settings.reserved != [0; 7] || settings.reserved_end != [0; 6] {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let stated = QosBytes {
        stated: settings.stated,
        congestion_control: settings.congestion_control,
        priority: settings.priority,
        reliability: settings.reliability,
        is_express: settings.is_express,
    }
    .levels(SETTINGS_KNOWN)?;
    // A member the program's struct ends before cannot be stated: it was read as zero.
    if settings.stated & past(settings.struct_size) != 0 {
        return Err(Z_EINVAL);
    }
    let mut levels = QosLevels::of_bits(stated.over(live.levels.to_bits()));
    if settings.stated & ZEXT_QOS_DESTINATION != 0 {
        let destination = match z_locality_t::from(settings.allowed_destination) {
            crate::locality::Z_LOCALITY_ANY => Locality::Any,
            crate::locality::Z_LOCALITY_SESSION_LOCAL => Locality::SessionLocal,
            crate::locality::Z_LOCALITY_REMOTE => Locality::Remote,
            _ => return Err(Z_EINVAL),
        };
        // A build that hands a write to none of the session's own subscribers has no destination of
        // them alone: a filter counting the peers for it would report a match for writes that
        // reach no one.
        if !cfg!(feature = "local-subscriber") && destination == Locality::SessionLocal {
            return Err(ZEXT_ERR_UNSUPPORTED);
        }
        // A write to one node reaches no subscriber of the session, as its declaration said.
        if fixed.addressed && destination.allows_local() {
            return Err(Z_EINVAL);
        }
        // There, the destination of everyone is the peers: zenoh-pico's write of one sends to the
        // network alone in such a build (`vendor/zenoh-pico/src/net/primitives.c` @
        // `#if Z_FEATURE_LOCAL_SUBSCRIBER == 1`), and the settings read back say what a write does.
        levels.destination = if cfg!(feature = "local-subscriber") {
            destination
        } else {
            Locality::Remote
        };
    }
    let mut next = LiveSettings { levels, ..live };
    if settings.stated & ZEXT_QOS_TIMESTAMP != 0 {
        next.timestamps = settings.is_timestamped != 0;
    }
    if settings.stated & ZEXT_QOS_MATCHING != 0 {
        next.matching = settings.is_matching != 0;
    }
    #[cfg(feature = "publish-retry")]
    if settings.stated & ZEXT_QOS_RETRY != 0 {
        if settings.retry.attempts != 0 {
            if !fixed.admits_retry {
                return Err(crate::result::ZEXT_ERR_POLICY_OFF);
            }
            if !wz_capi_coop::CARRIES_ADMISSION_RETRY {
                return Err(ZEXT_ERR_UNSUPPORTED);
            }
        }
        next.retry = settings.retry;
    }
    Ok(next)
}

/// Write the settings `publisher` sends with into `out`, every member stated: its congestion
/// control, priority, reliability, express flag, destination, timestamping, whether it takes
/// matching listeners and, with the `publish-retry` capability, retry, as a change last left them.
/// `Z_OK`; `Z_ERR_NULL` for a null `publisher` or `out`; `Z_EINVAL` for a `struct_size` short of
/// the base; `Z_ERR_SESSION_CLOSED` for a publisher whose session is gone. Nothing is written when refused.
///
/// # Safety
/// `publisher` is null or a live loaned publisher; `out` is null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_get_settings(
    publisher: *const z_loaned_publisher_t,
    out: *mut zext_publisher_settings_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's: a null or live loaned publisher.
        let handle = match unsafe { publisher_on(publisher) } {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        // SAFETY: the caller's.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        let mut settings = settings_of(handle.settings());
        // A member past the program's struct is not written, and so not stated: the settings read
        // back would otherwise change it to the zero it is read as.
        settings.stated &= !past(out.room());
        out.put(&settings);
        Z_OK
    })
}

/// Change the members `settings` states of the settings `publisher` sends with, from its next
/// write on; a write in flight on another thread is sent wholly with the settings before or wholly
/// with those after, and judged by the destination it read. A changed destination moves what the
/// publisher's write filter counts and its matching listeners are told by. A publisher set to
/// timestamp its writes gives each put and delete that states no time of its own the session's
/// next time, as `z_timestamp_new` gives it, and a write the session has no time for is refused
/// with that function's code. A publisher given a retry offers each put and delete that states
/// none of its own again to the links that had no room, and one of no attempts takes the retry
/// away. A publisher that takes no matching listener refuses one declared on it from then on
/// (`ZEXT_ERR_POLICY_OFF`); those it has are told as before.
/// Refused, the publisher left as it was: `Z_ERR_NULL` for a null `publisher` or `settings`;
/// `Z_ERR_SESSION_CLOSED` for a publisher whose session is gone;
/// `Z_EINVAL` for a `struct_size` short of the base, a value a member's enum does not name,
/// or a destination admitting the session's own entities on a publisher
/// declared for one node; `ZEXT_ERR_POLICY_OFF` for a retry while the session's
/// `publisher-admission-retry` is off; the code of a session with no room to keep a retry in;
/// `ZEXT_ERR_UNSUPPORTED` for a member this library does not have (a bit of `stated`, a reserved
/// byte or a byte past its struct that is not zero) and for a destination admitting the session's
/// own subscribers in a build that delivers to none of them; `Z_ERR_GENERIC` for a publisher of a
/// closed session.
///
/// # Safety
/// `publisher` is null or a live loaned publisher; `settings` is null or a struct of
/// `struct_size` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_set_settings(
    publisher: *const z_loaned_publisher_t,
    settings: *const zext_publisher_settings_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's: a null or live loaned publisher.
        let handle = match unsafe { publisher_on(publisher) } {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        // SAFETY: the caller's.
        let settings = match unsafe { crate::sized_in::read_in(settings) } {
            Ok(settings) => settings,
            Err(code) => return code,
        };
        // Whether its session lets a publish state a retry stands for the session's life, so it is
        // read once, before the change.
        #[cfg(feature = "publish-retry")]
        let admits_retry = handle.admits_retry();
        handle
            .change_settings(|live, addressed| {
                let fixed = Fixed {
                    addressed,
                    #[cfg(feature = "publish-retry")]
                    admits_retry,
                };
                changed(&settings, live, fixed)
            })
            .map_or_else(|code| code, |()| Z_OK)
    })
}

/// Write the parts of the encoding `publisher`'s puts that state none go with into `out`, as
/// `zext_encoding_get_parts` writes an encoding's: the one its metadata was changed to
/// (`crate::publisher_metadata`), or the one it was declared with. The text is of its id in the
/// library's table and the schema lies where the publisher keeps it, valid until its metadata is
/// changed or it is undeclared. `Z_OK`; `Z_ERR_NULL`
/// for a null `publisher` or `out`; `Z_EINVAL` for a `struct_size` short of the base;
/// `ZEXT_ERR_NOT_FOUND` for a publisher with no encoding; `Z_ERR_SESSION_CLOSED` for a publisher whose session is gone. Nothing is
/// written when refused.
///
/// # Safety
/// `publisher` is null or a live loaned publisher; `out` is null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_get_encoding(
    publisher: *const z_loaned_publisher_t,
    out: *mut zext_encoding_parts_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's: a null or live loaned publisher.
        let handle = match unsafe { publisher_on(publisher) } {
            Ok(handle) => handle,
            Err(code) => return code,
        };
        // SAFETY: the caller's.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        // SAFETY: the parts are copied here, and the program reads the schema under the rule above.
        match unsafe { handle.encoding() } {
            Some(encoding) => {
                let schema = encoding.schema.unwrap_or_default();
                out.put(&parts_of(encoding.packed_id >> 1, schema, || {
                    Split::of(schema)
                }));
                Z_OK
            }
            None => ZEXT_ERR_NOT_FOUND,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::publication::{
        ZEXT_QOS_CONGESTION_CONTROL, ZEXT_QOS_EXPRESS, ZEXT_QOS_PRIORITY, ZEXT_QOS_RELIABILITY,
    };
    use crate::result::Z_ERR_NULL;
    use wz_session_core::qos::Priority;

    fn levels() -> QosLevels {
        QosLevels {
            congestion_control: CongestionControl::Drop,
            priority: Priority::DataHigh,
            is_express: false,
            reliability: Reliability::Reliable,
            destination: Locality::Remote,
        }
    }

    /// [`levels`], of a publisher that timestamps none of its writes.
    fn live() -> LiveSettings {
        LiveSettings {
            levels: levels(),
            timestamps: false,
            matching: true,
            retry: zext_retry_t::default(),
        }
    }

    /// A publisher on a session that lets a publish state a retry, sending to one node alone where
    /// `addressed`.
    fn fixed(addressed: bool) -> Fixed {
        Fixed {
            addressed,
            #[cfg(feature = "publish-retry")]
            admits_retry: true,
        }
    }

    /// [`fixed`], sending to every node.
    fn unaddressed() -> Fixed {
        fixed(false)
    }

    fn stating(stated: u32) -> zext_publisher_settings_t {
        zext_publisher_settings_t {
            struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
            stated,
            ..settings_of(live())
        }
    }

    /// The struct has no padding on this target: its members' bytes add up to its size. Turned
    /// red by a member added or resized without the reserved bytes moving with it.
    #[test]
    fn the_settings_have_no_padding() {
        let members = core::mem::size_of::<usize>() + 4 + 5 + 7 + 2 + 6 + 8;
        assert_eq!(core::mem::size_of::<zext_publisher_settings_t>(), members);
    }

    /// The bytes read back are zenoh-pico's values, every member stated. Turned red by a
    /// reliability written in wz's order, or a member left unstated.
    #[test]
    fn the_settings_read_as_pico_values() {
        let read = settings_of(LiveSettings {
            levels: QosLevels {
                congestion_control: CongestionControl::Block,
                priority: Priority::InteractiveLow,
                is_express: true,
                reliability: Reliability::BestEffort,
                destination: Locality::SessionLocal,
            },
            timestamps: true,
            matching: false,
            retry: zext_retry_t {
                attempts: 3,
                delay_us: 40,
            },
        });
        assert_eq!((read.retry.attempts, read.retry.delay_us), (3, 40));
        assert_eq!(read.is_matching, 0);
        assert_eq!(read.stated, SETTINGS_KNOWN);
        assert_eq!(
            crate::c_enum::PicoEnum::from(read.congestion_control),
            crate::qos::Z_CONGESTION_CONTROL_BLOCK
        );
        assert_eq!(read.priority, 3);
        assert_eq!(
            crate::c_enum::PicoEnum::from(read.reliability),
            crate::pubsub::Z_RELIABILITY_BEST_EFFORT
        );
        assert_eq!(read.is_express, 1);
        assert_eq!(read.is_timestamped, 1);
        assert_eq!(
            z_locality_t::from(read.allowed_destination),
            crate::locality::Z_LOCALITY_SESSION_LOCAL
        );
        let plain = settings_of(live());
        assert_eq!(
            crate::c_enum::PicoEnum::from(plain.congestion_control),
            crate::qos::Z_CONGESTION_CONTROL_DROP
        );
        assert_eq!(
            crate::c_enum::PicoEnum::from(plain.reliability),
            crate::pubsub::Z_RELIABILITY_RELIABLE
        );
        assert_eq!(plain.is_express, 0);
        assert_eq!(plain.is_timestamped, 0);
        assert_eq!(plain.reserved, [0; 7]);
        assert_eq!(plain.reserved_end, [0; 6]);
        assert_eq!(plain.retry, zext_retry_t::default());
    }

    /// A change lays the stated members alone over the levels, and the settings read back, handed
    /// to the change whole, change nothing. Turned red by an unstated member taken from the
    /// struct, or by the read-back destination refused.
    #[test]
    fn a_change_lays_only_what_it_states() {
        let mut settings = stating(ZEXT_QOS_PRIORITY | ZEXT_QOS_EXPRESS);
        settings.priority = 6;
        settings.is_express = 1;
        settings.congestion_control = 1;
        settings.reliability = 1;
        settings.is_timestamped = 1;
        let taken = changed(&settings, live(), unaddressed()).expect("taken");
        assert_eq!(
            taken,
            LiveSettings {
                levels: QosLevels {
                    priority: Priority::from_wire(6),
                    is_express: true,
                    ..levels()
                },
                ..live()
            }
        );
        let mut settings = stating(ZEXT_QOS_CONGESTION_CONTROL | ZEXT_QOS_RELIABILITY);
        settings.congestion_control = 1;
        settings.reliability = 1;
        let stamping = LiveSettings {
            timestamps: true,
            ..live()
        };
        assert_eq!(
            changed(&settings, stamping, unaddressed()),
            Ok(LiveSettings {
                levels: QosLevels {
                    congestion_control: CongestionControl::Block,
                    reliability: Reliability::BestEffort,
                    ..levels()
                },
                ..stamping
            })
        );
        let mut settings = stating(ZEXT_QOS_TIMESTAMP);
        settings.is_timestamped = 1;
        assert_eq!(
            changed(&settings, live(), unaddressed()),
            Ok(stamping),
            "on"
        );
        settings.is_timestamped = 0;
        assert_eq!(
            changed(&settings, stamping, unaddressed()),
            Ok(live()),
            "off"
        );
        for kept in [live(), stamping] {
            assert_eq!(
                changed(&settings_of(kept), kept, unaddressed()),
                Ok(kept),
                "the settings read back are taken as they are"
            );
        }
    }

    /// Refused changes: a bit or a reserved byte this library does not have, a value no enum
    /// names. Turned red by a change that takes any of them.
    #[test]
    fn a_change_refuses_what_it_cannot_take() {
        let base = live();
        assert_eq!(
            changed(&stating(1 << 31), base, unaddressed()),
            Err(ZEXT_ERR_UNSUPPORTED),
            "a bit past the members"
        );
        let mut reserved = stating(0);
        reserved.reserved[6] = 1;
        assert_eq!(
            changed(&reserved, base, unaddressed()),
            Err(ZEXT_ERR_UNSUPPORTED)
        );
        let mut reserved = stating(0);
        reserved.reserved_end[5] = 1;
        assert_eq!(
            changed(&reserved, base, unaddressed()),
            Err(ZEXT_ERR_UNSUPPORTED)
        );
        for bit in [ZEXT_QOS_TIMESTAMP, ZEXT_QOS_MATCHING] {
            let mut short = stating(bit);
            short.struct_size = crate::struct_bases::zext_publisher_settings_t;
            assert_eq!(
                changed(&short, base, unaddressed()),
                Err(Z_EINVAL),
                "a member stated past the program's struct: {bit:#x}"
            );
        }
        for (bit, set) in [
            (
                ZEXT_QOS_PRIORITY,
                (|s: &mut zext_publisher_settings_t| s.priority = 0)
                    as fn(&mut zext_publisher_settings_t),
            ),
            (ZEXT_QOS_PRIORITY, |s| s.priority = 8),
            (ZEXT_QOS_CONGESTION_CONTROL, |s| s.congestion_control = 2),
            (ZEXT_QOS_RELIABILITY, |s| s.reliability = 2),
            (ZEXT_QOS_DESTINATION, |s| s.allowed_destination = 3),
        ] {
            let mut settings = stating(bit);
            set(&mut settings);
            assert_eq!(
                changed(&settings, base, unaddressed()),
                Err(Z_EINVAL),
                "{settings:?}"
            );
        }
    }

    /// Whether the publisher takes matching listeners is changed where it is stated, either way,
    /// and kept where it is not, in what is taken and in the word a live publisher keeps. Turned
    /// red by a member laid over unstated, or a change that takes one way alone.
    #[test]
    fn a_publisher_takes_matching_listeners_until_a_change_says_otherwise() {
        let without = LiveSettings {
            matching: false,
            ..live()
        };
        let mut settings = stating(ZEXT_QOS_MATCHING);
        settings.is_matching = 0;
        assert_eq!(changed(&settings, live(), unaddressed()), Ok(without));
        settings.is_matching = 1;
        assert_eq!(changed(&settings, without, unaddressed()), Ok(live()));
        settings.stated = ZEXT_QOS_PRIORITY;
        assert_eq!(
            changed(&settings, without, unaddressed()),
            Ok(without),
            "kept where it is not stated"
        );
        assert_eq!(
            changed(&settings_of(without), without, unaddressed()),
            Ok(without),
            "the settings read back"
        );
    }

    /// A retry is laid over the settings where it is stated, one of no attempts takes it away, and
    /// one not stated is kept; refused on a session whose policy lets none be stated, which may
    /// still take a retry away. A struct that ends before the member states it nowhere. Turned red by a retry
    /// left as it was, one taken unstated, or a policy that is not read.
    #[cfg(feature = "publish-retry")]
    #[test]
    fn a_retry_is_changed_where_the_session_lets_one_be_stated() {
        let retry = |attempts, delay_us| zext_retry_t { attempts, delay_us };
        let given = |retry| zext_publisher_settings_t {
            retry,
            ..stating(ZEXT_QOS_RETRY)
        };
        let off = Fixed {
            admits_retry: false,
            ..unaddressed()
        };
        let retried = LiveSettings {
            retry: retry(3, 40),
            ..live()
        };
        let carried = |settings| {
            if wz_capi_coop::CARRIES_ADMISSION_RETRY {
                Ok(settings)
            } else {
                Err(ZEXT_ERR_UNSUPPORTED)
            }
        };
        assert_eq!(
            changed(&given(retry(3, 40)), live(), unaddressed()),
            carried(retried)
        );
        assert_eq!(
            changed(&settings_of(retried), retried, unaddressed()),
            carried(retried),
            "the settings read back"
        );
        assert_eq!(
            changed(&stating(ZEXT_QOS_PRIORITY), retried, unaddressed()).map(|live| live.retry),
            Ok(retried.retry),
            "kept"
        );
        for on in [unaddressed(), off] {
            assert_eq!(changed(&given(retry(0, 0)), retried, on), Ok(live()));
            // A delay of no attempts is none, and reads back as it was stated.
            assert_eq!(
                changed(&given(retry(0, 5)), retried, on).map(|live| live.retry),
                Ok(retry(0, 5))
            );
        }
        assert_eq!(
            changed(&given(retry(3, 40)), live(), off),
            Err(crate::result::ZEXT_ERR_POLICY_OFF)
        );
        let mut short = given(retry(3, 40));
        short.struct_size = HOLDS_RETRY - 1;
        assert_eq!(changed(&short, live(), unaddressed()), Err(Z_EINVAL));
    }

    /// A retry counts past a byte, waits past a word of milliseconds or not at all, and one of no
    /// further pass is none: no such value is refused, and each reads back as it was stated. Turned
    /// red by a count or a wait cut to fewer bits, or by a wait of zero refused as a spin.
    #[cfg(feature = "publish-retry")]
    #[test]
    fn a_retry_takes_every_count_and_every_wait() {
        for (attempts, delay) in [
            (256, 5),
            (u32::MAX, 1),
            (3, 0),
            (3, 999),
            (1, u32::MAX),
            (0, 5),
        ] {
            let mut settings = stating(ZEXT_QOS_RETRY);
            settings.retry = zext_retry_t {
                attempts,
                delay_us: delay,
            };
            let taken =
                changed(&settings, live(), unaddressed()).map(|live| settings_of(live).retry);
            if wz_capi_coop::CARRIES_ADMISSION_RETRY || attempts == 0 {
                assert_eq!(taken, Ok(settings.retry));
            } else {
                assert_eq!(taken, Err(ZEXT_ERR_UNSUPPORTED));
            }
        }
    }

    /// A build without the retry has no member of it: stating one is refused as a bit the library
    /// does not have, and the settings read back state none. Turned red by the bit taken and the
    /// retry dropped.
    #[cfg(not(feature = "publish-retry"))]
    #[test]
    fn a_build_without_the_retry_refuses_it() {
        assert_eq!(
            changed(&stating(ZEXT_QOS_RETRY), live(), unaddressed()),
            Err(ZEXT_ERR_UNSUPPORTED)
        );
        assert_eq!(settings_of(live()).stated & ZEXT_QOS_RETRY, 0);
    }

    /// A destination is changed as the other members are, alone where it alone is stated. In a build
    /// that delivers to none of the session's own subscribers `Any` is taken and kept as `Remote`,
    /// the peers it reaches, and `SessionLocal`, which reaches no one, is refused; on a publisher
    /// addressed to one node one that admits the session's own entities is refused with
    /// `Z_EINVAL`, and `Remote`, the one it has, is taken. Turned red by `Any` refused or kept as
    /// `Any` in such a build, a destination left as it was, or one admitting the session taken for
    /// a publisher whose writes go to one node.
    #[test]
    fn a_destination_is_changed_unless_its_publisher_is_for_one_node() {
        let base = live();
        for other in [Locality::Any, Locality::SessionLocal, Locality::Remote] {
            let mut settings = stating(ZEXT_QOS_DESTINATION);
            settings.allowed_destination = other as u8;
            let kept = match other {
                Locality::SessionLocal if !cfg!(feature = "local-subscriber") => None,
                Locality::Any if !cfg!(feature = "local-subscriber") => Some(Locality::Remote),
                other => Some(other),
            };
            assert_eq!(
                changed(&settings, base, unaddressed()),
                kept.map(|destination| LiveSettings {
                    levels: QosLevels {
                        destination,
                        ..base.levels
                    },
                    ..base
                })
                .ok_or(ZEXT_ERR_UNSUPPORTED),
                "{other:?}"
            );
            assert_eq!(
                changed(&settings, base, fixed(true)),
                match (kept, other.allows_local()) {
                    (None, _) => Err(ZEXT_ERR_UNSUPPORTED),
                    (Some(_), true) => Err(Z_EINVAL),
                    (Some(_), false) => Ok(base),
                },
                "addressed: {other:?}"
            );
        }
        let mut settings = stating(ZEXT_QOS_PRIORITY);
        settings.priority = 6;
        settings.allowed_destination = Locality::Any as u8;
        assert_eq!(
            changed(&settings, base, unaddressed()).map(|live| live.levels.destination),
            Ok(base.levels.destination),
            "CONTROL: a destination not stated is not changed"
        );
    }

    /// The three doors refuse a null publisher, writing nothing. Turned red by a door that
    /// dereferences it.
    #[test]
    fn a_null_publisher_is_refused() {
        let mut out = stating(0);
        let mut parts = core::mem::MaybeUninit::<zext_encoding_parts_t>::zeroed();
        // SAFETY: a null publisher and live locals.
        unsafe {
            assert_eq!(
                zext_publisher_get_settings(core::ptr::null(), &mut out),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_publisher_set_settings(core::ptr::null(), &out),
                Z_ERR_NULL
            );
            assert_eq!(
                zext_publisher_get_encoding(core::ptr::null(), parts.as_mut_ptr()),
                Z_ERR_NULL
            );
        }
        assert_eq!(out, stating(0));
    }
}

#[cfg(all(
    test,
    feature = "peer",
    feature = "config-limits",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
mod sessions {
    use core::ffi::{c_int, c_void};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::result::Z_ERR_NULL;
    use wz_capi_port::SessionApi as _;

    use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t};
    use crate::encoding::{z_encoding_from_str, z_encoding_move, z_owned_encoding_t};
    use crate::publication::{ZEXT_QOS_EXPRESS, ZEXT_QOS_PRIORITY};
    use crate::sim_world::{Node, World};
    use crate::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_sample, z_closure_sample_move,
        z_declare_publisher, z_declare_subscriber, z_loaned_sample_t, z_owned_closure_sample_t,
        z_owned_publisher_t, z_owned_subscriber_t, z_publisher_drop, z_publisher_loan,
        z_publisher_move, z_publisher_options_default, z_publisher_options_t, z_publisher_put,
        z_sample_keyexpr, z_sample_priority, z_session_loan, z_subscriber_drop, z_subscriber_move,
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    };

    /// The key and priority of each sample a subscriber heard.
    unsafe extern "C" fn hear(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let heard = &*context.cast::<Mutex<Vec<(String, c_int)>>>();
        let key = crate::keyexpr::keyexpr_str(z_sample_keyexpr(sample)).unwrap_or_default();
        heard
            .lock()
            .expect("the list")
            .push((key.to_owned(), z_sample_priority(sample)));
    }

    /// A session of `world`, listening when `key` is `Z_CONFIG_LISTEN_KEY` and dialling the
    /// listener otherwise, with room for a subscriber and two publishers.
    fn open(world: &Arc<World>, key: u8) -> Node {
        world.limit_next_open("MAX_SUBSCRIPTIONS=4,MAX_PUBLISHERS=2,MAX_DECLARED_KEYEXPRS=8");
        if key == Z_CONFIG_LISTEN_KEY {
            world.listening()
        } else {
            world.dialling()
        }
    }

    fn key(text: &'static str) -> z_loaned_keyexpr_t {
        z_loaned_keyexpr_t::borrowed(text.as_ptr(), text.len())
    }

    unsafe fn put(publisher: &z_owned_publisher_t) {
        let mut bytes: z_owned_bytes_t = core::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
        assert_eq!(
            z_publisher_put(
                z_publisher_loan(publisher),
                z_bytes_move(&mut bytes),
                core::ptr::null()
            ),
            Z_OK
        );
    }

    /// Turn `world` until `done`, putting through `publisher` before each look.
    unsafe fn until_heard(
        world: &World,
        what: &str,
        publisher: &z_owned_publisher_t,
        mut done: impl FnMut() -> bool,
    ) {
        world.turns_until(what, || {
            put(publisher);
            done()
        });
    }

    unsafe fn read(publisher: &z_owned_publisher_t) -> zext_publisher_settings_t {
        let mut out = zext_publisher_settings_t {
            struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
            ..zext_publisher_settings_t::default()
        };
        assert_eq!(
            zext_publisher_get_settings(z_publisher_loan(publisher), &mut out),
            Z_OK
        );
        out
    }

    fn parts() -> zext_encoding_parts_t {
        zext_encoding_parts_t {
            struct_size: core::mem::size_of::<zext_encoding_parts_t>(),
            id: 0xA5A5,
            reserved: [0xA5; 6],
            mime: core::ptr::null(),
            mime_len: 0,
            schema: core::ptr::null(),
            schema_len: 0,
            text_mime: core::ptr::null(),
            text_mime_len: 0,
            text_schema: core::ptr::null(),
            text_schema_len: 0,
        }
    }

    /// A publisher declared with priority 3 is heard with it, reads it back, and once changed to
    /// 6 is heard with 6 on its next bare put, its other settings as they were; refused changes
    /// leave it as it is, and the settings read back are taken whole. A publisher declared with
    /// an encoding reads it as its parts, the schema where the publisher keeps it, and one
    /// declared with none answers `ZEXT_ERR_NOT_FOUND`, nothing written. The bare put goes the plain
    /// way the filter's row keeps, worked out from priority 3: turned red by a change that leaves
    /// that plain form standing as it was (`WriteFilter::follow_plain`), or one that stores
    /// nothing. Once its session is closed a change is refused with `Z_ERR_GENERIC`, as a
    /// filter's row on a closed session is, and changes nothing: turned red by a change stored
    /// with no hold of the session (`WriteFilter::change_settings` answering `Ok` where
    /// `WriteFilter::change` answered `None`).
    #[test]
    fn a_publisher_is_heard_with_the_settings_it_was_changed_to() {
        let world = World::new();
        let heard = Mutex::new(Vec::<(String, c_int)>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        let heard_with = |priority: c_int| {
            heard
                .lock()
                .expect("the list")
                .iter()
                .any(|(key, heard)| key == "demo/pubset/plain" && *heard == priority)
        };
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let all = key("demo/pubset/**");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &all,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY);
            let zs = z_session_loan(&*dialler);

            let mut options: z_publisher_options_t = core::mem::zeroed();
            z_publisher_options_default(&mut options);
            options.priority = 3;
            let plain = key("demo/pubset/plain");
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(zs, &mut publisher, &plain, &options),
                Z_OK
            );
            let declared = read(&publisher);
            assert_eq!(declared.stated, SETTINGS_KNOWN);
            assert_eq!(declared.priority, 3);
            assert_eq!(
                declared.struct_size,
                core::mem::size_of::<zext_publisher_settings_t>()
            );
            until_heard(&world, "the declared priority", &publisher, || {
                heard_with(3)
            });

            let mut change = zext_publisher_settings_t {
                struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                stated: ZEXT_QOS_PRIORITY,
                priority: 6,
                ..zext_publisher_settings_t::default()
            };
            let loaned = z_publisher_loan(&publisher);
            assert_eq!(zext_publisher_set_settings(loaned, &change), Z_OK);
            let changed = read(&publisher);
            assert_eq!(
                changed,
                zext_publisher_settings_t {
                    priority: 6,
                    ..declared
                },
                "the priority alone changed"
            );
            until_heard(&world, "the changed priority", &publisher, || heard_with(6));

            // Refused, nothing changes.
            change.priority = 0;
            assert_eq!(zext_publisher_set_settings(loaned, &change), Z_EINVAL);
            change.priority = 2;
            change.reserved[0] = 1;
            assert_eq!(
                zext_publisher_set_settings(loaned, &change),
                ZEXT_ERR_UNSUPPORTED
            );
            change.reserved[0] = 0;
            change.stated = ZEXT_QOS_PRIORITY | 1 << 31;
            assert_eq!(
                zext_publisher_set_settings(loaned, &change),
                ZEXT_ERR_UNSUPPORTED
            );
            assert_eq!(
                zext_publisher_set_settings(loaned, core::ptr::null()),
                Z_ERR_NULL
            );
            assert_eq!(read(&publisher), changed, "every refusal left it as it was");
            let mut moved = changed;
            moved.allowed_destination = if changed.allowed_destination == Locality::Any as u8 {
                Locality::Remote as u8
            } else {
                Locality::Any as u8
            };
            if cfg!(feature = "local-subscriber") {
                assert_eq!(zext_publisher_set_settings(loaned, &moved), Z_OK);
                assert_eq!(read(&publisher), moved, "the destination alone moved");
            } else {
                assert_eq!(
                    zext_publisher_set_settings(loaned, &moved),
                    Z_OK,
                    "the peers of `Any`, in a build that delivers to none of the session's own"
                );
                assert_eq!(read(&publisher), changed, "kept as the `Remote` it was");
                moved.allowed_destination = Locality::SessionLocal as u8;
                assert_eq!(
                    zext_publisher_set_settings(loaned, &moved),
                    ZEXT_ERR_UNSUPPORTED,
                    "a destination that reaches no one"
                );
                assert_eq!(read(&publisher), changed, "left as it was");
            }
            assert_eq!(
                zext_publisher_set_settings(loaned, &changed),
                Z_OK,
                "the settings read back are taken whole"
            );
            crate::sized_in::the_size_rule_holds::<zext_publisher_settings_t>(
                &zext_publisher_settings_t::default(),
                Z_OK,
                |at| zext_publisher_set_settings(loaned, at),
            );
            crate::sized::a_short_struct_is_refused_untouched(
                |at| zext_publisher_get_settings(loaned, at),
                Z_EINVAL,
            );
            assert_eq!(read(&publisher), changed);

            // An encoding's parts, and none.
            let mut out = parts();
            assert_eq!(
                zext_publisher_get_encoding(loaned, &mut out),
                ZEXT_ERR_NOT_FOUND
            );
            assert_eq!(out, parts(), "nothing written");
            let mut encoding = z_owned_encoding_t::null_value();
            assert_eq!(
                z_encoding_from_str(&mut encoding, c"text/plain;utf8".as_ptr()),
                Z_OK
            );
            let mut options: z_publisher_options_t = core::mem::zeroed();
            z_publisher_options_default(&mut options);
            options.encoding = z_encoding_move(&mut encoding).cast();
            let typed = key("demo/pubset-typed/x");
            let mut with_encoding: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(zs, &mut with_encoding, &typed, &options),
                Z_OK
            );
            assert_eq!(
                zext_publisher_get_encoding(z_publisher_loan(&with_encoding), &mut out),
                Z_OK
            );
            let text = |at: *const u8, len: usize| core::slice::from_raw_parts(at, len);
            assert_eq!(text(out.mime.cast(), out.mime_len), b"text/plain");
            assert_eq!(text(out.schema, out.schema_len), b"utf8");
            let mut change = zext_publisher_settings_t {
                struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                stated: ZEXT_QOS_EXPRESS,
                is_express: 1,
                ..zext_publisher_settings_t::default()
            };
            assert_eq!(
                zext_publisher_set_settings(z_publisher_loan(&with_encoding), &change),
                Z_OK
            );
            let mut again = parts();
            assert_eq!(
                zext_publisher_get_encoding(z_publisher_loan(&with_encoding), &mut again),
                Z_OK
            );
            assert_eq!(again, out, "a change of its settings keeps its encoding");
            assert_eq!(read(&with_encoding).is_express, 1);
            change.struct_size = 0;
            assert_eq!(
                zext_publisher_set_settings(z_publisher_loan(&with_encoding), &change),
                Z_EINVAL
            );

            // A publisher of a closed session has no row to change under its hold: refused, the
            // settings read back as they were.
            let mut dialler = dialler;
            assert_eq!(world.close(&mut dialler), Z_OK);
            let before = read(&publisher);
            let mut express = changed;
            express.is_express = u8::from(changed.is_express == 0);
            assert_eq!(
                zext_publisher_set_settings(z_publisher_loan(&publisher), &express),
                crate::result::Z_ERR_GENERIC,
                "a closed session"
            );
            assert_eq!(read(&publisher), before, "left as it was");

            z_publisher_drop(z_publisher_move(&mut with_encoding));
            z_publisher_drop(z_publisher_move(&mut publisher));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }

    /// A publisher's bare puts are sent from their plan again once its settings are changed, and
    /// once they are changed back: the first put after a change plans the way with the new
    /// settings, the next is sent from it, and both are heard with the new priority. One whose
    /// writes carry a time is planned as any, and one that retries them keeps no plan until that is
    /// taken away. Turned red by a change after which no way is stated (`WriteFilter::follow_plain`),
    /// one stated before the row's reach moved, or one a put that retries is sent from.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the publisher stamps its writes with the host's wall clock, which the interpreter keeps from its run"
    )]
    fn a_changed_publishers_bare_puts_are_sent_from_a_plan_again() {
        use crate::pubsub::send_rows::kept;
        let world = World::new();
        let heard = Mutex::new(Vec::<(String, c_int)>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        let count = || heard.lock().expect("the list").len();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let at = key("demo/pubplan/a");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &at,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY);
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&*dialler),
                    &mut publisher,
                    &at,
                    core::ptr::null()
                ),
                Z_OK
            );
            let from_a_plan = || {
                let before = kept();
                put(&publisher);
                kept() - before
            };
            world.turns_until("a put from its plan", || from_a_plan() > 0);
            world.turns_to_rest();
            let declared = read(&publisher);
            let loaned = z_publisher_loan(&publisher);
            // The puts after `settings` are stated: how many of two were sent from a plan, both
            // heard with `settings`' priority.
            let two_after = |settings: &zext_publisher_settings_t| {
                assert_eq!(zext_publisher_set_settings(loaned, settings), Z_OK);
                let before = count();
                let planned = [from_a_plan(), from_a_plan()];
                world.turns_until("the two puts", || count() == before + 2);
                assert!(
                    heard.lock().expect("the list")[before..]
                        .iter()
                        .all(|(_, priority)| *priority == c_int::from(settings.priority)),
                    "{settings:?}"
                );
                planned
            };
            let mut priority = declared;
            priority.priority = 6;
            let mut congestion = declared;
            congestion.congestion_control = 1;
            let mut express = declared;
            express.is_express = 1;
            let mut destination = declared;
            destination.allowed_destination = Locality::Remote as u8;
            for changed in [priority, congestion, express, destination] {
                let moves = changed != declared;
                assert_eq!(
                    two_after(&changed),
                    [usize::from(!moves), 1],
                    "planned again: {changed:?}"
                );
                assert_eq!(
                    two_after(&declared),
                    [usize::from(!moves), 1],
                    "and once it is changed back: {changed:?}"
                );
            }
            let mut stamped = declared;
            stamped.is_timestamped = 1;
            assert_eq!(two_after(&stamped), [0, 1], "each put carries a time");
            assert_eq!(two_after(&declared), [0, 1], "none of them after");
            #[cfg(feature = "publish-retry")]
            {
                let mut retried = declared;
                retried.retry = zext_retry_t {
                    attempts: 2,
                    delay_us: 5,
                };
                if zext_publisher_set_settings(loaned, &retried) == Z_OK {
                    assert_eq!([from_a_plan(), from_a_plan()], [0, 0], "with a retry");
                    assert_eq!(two_after(&declared), [0, 1], "none after");
                }
            }
            z_publisher_drop(z_publisher_move(&mut publisher));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }

    /// What a subscriber heard of each sample: its kind, and its time with the id that gave it.
    type Stamped = (crate::pubsub::z_sample_kind_t, Option<(u64, [u8; 16])>);

    unsafe extern "C" fn hear_stamp(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let heard = &*context.cast::<Mutex<Vec<Stamped>>>();
        let stamp = crate::pubsub::z_sample_timestamp(sample);
        let stamp = (!stamp.is_null()).then(|| ((*stamp).time, (*stamp).id.id));
        heard
            .lock()
            .expect("the list")
            .push((crate::pubsub::z_sample_kind(sample), stamp));
    }

    /// A publisher set to timestamp its writes is heard, a put and a delete alike, with times its
    /// own session gives: the session's id, each later than the one before, and earlier than the
    /// next `z_timestamp_new` gives. A time a put states is kept, and the publisher set back is
    /// heard with none, as it was before. Turned red by a bare put sent the plain way past the
    /// stamp, a stamp laid over a stated time, or a stamp of a clock apart from the session's.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the publisher stamps its writes with the host's wall clock, which the interpreter keeps from its run"
    )]
    fn a_publisher_set_to_timestamp_is_heard_with_its_sessions_times() {
        let world = World::new();
        let heard = Mutex::new(Vec::<Stamped>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        let count = || heard.lock().expect("the list").len();
        let last = || *heard.lock().expect("the list").last().expect("one heard");
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(&mut closure, Some(hear_stamp), None, ctx),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let at = key("demo/pubstamp/a");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &at,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY);
            let zs = z_session_loan(&*dialler);
            let zid = crate::session::engine_held(
                crate::session::session_handle(zs).expect("an open session"),
            )
            .zid();
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(zs, &mut publisher, &at, core::ptr::null()),
                Z_OK
            );
            until_heard(&world, "the first put", &publisher, || count() > 0);
            world.turns_to_rest();
            assert!(
                heard
                    .lock()
                    .expect("the list")
                    .iter()
                    .all(|(_, at)| at.is_none()),
                "CONTROL: a publisher declared plainly timestamps none of its writes"
            );
            // Make one write and hand back the sample it was heard as.
            let one = |write: &dyn Fn()| {
                let before = count();
                write();
                world.turns_until("one write", || count() > before);
                assert_eq!(count(), before + 1);
                last()
            };
            let loaned = z_publisher_loan(&publisher);
            let set = |on: u8| {
                let change = zext_publisher_settings_t {
                    struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                    stated: ZEXT_QOS_TIMESTAMP,
                    is_timestamped: on,
                    ..zext_publisher_settings_t::default()
                };
                assert_eq!(zext_publisher_set_settings(loaned, &change), Z_OK);
                assert_eq!(read(&publisher).is_timestamped, on);
            };
            set(1);
            let first = one(&|| put(&publisher));
            let second = one(&|| put(&publisher));
            let deleted = one(&|| {
                assert_eq!(
                    crate::pubsub::z_publisher_delete(loaned, core::ptr::null()),
                    Z_OK
                );
            });
            assert_eq!(deleted.0, crate::pubsub::Z_SAMPLE_KIND_DELETE);
            let mut before = 0;
            for (_, stamp) in [first, second, deleted] {
                let (time, id) = stamp.expect("a stamped write");
                assert_eq!(id, zid, "the session's id");
                assert!(time > before, "{time} after {before}");
                before = time;
            }
            let mut asked: crate::pubsub::z_timestamp_t = core::mem::zeroed();
            assert_eq!(crate::pubsub::z_timestamp_new(&mut asked, zs), Z_OK);
            assert!(asked.time > before, "one order with the program's own");

            let mut options: crate::pubsub::z_publisher_put_options_t = core::mem::zeroed();
            crate::pubsub::z_publisher_put_options_default(&mut options);
            let stated = crate::pubsub::z_timestamp_t {
                valid: true,
                id: crate::zid::z_id_t { id: [7; 16] },
                time: 42,
            };
            options.timestamp = core::ptr::from_ref(&stated).cast_mut();
            let (_, kept) = one(&|| {
                let mut bytes: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
                assert_eq!(
                    z_publisher_put(loaned, z_bytes_move(&mut bytes), &options),
                    Z_OK
                );
            });
            assert_eq!(kept, Some((42, [7; 16])), "a stated time is kept");

            // A program built before the member is told nothing of it, and the settings it reads
            // back and hands in leave it as it was.
            let mut older = zext_publisher_settings_t {
                struct_size: crate::struct_bases::zext_publisher_settings_t,
                is_timestamped: 0xA5,
                ..zext_publisher_settings_t::default()
            };
            assert_eq!(zext_publisher_get_settings(loaned, &mut older), Z_OK);
            assert_eq!(
                older.struct_size,
                crate::struct_bases::zext_publisher_settings_t
            );
            assert_eq!(
                older.stated,
                SETTINGS_KNOWN & !past(crate::struct_bases::zext_publisher_settings_t)
            );
            assert_eq!(
                older.is_timestamped, 0xA5,
                "nothing written past its struct"
            );
            assert_eq!(zext_publisher_set_settings(loaned, &older), Z_OK);
            assert_eq!(read(&publisher).is_timestamped, 1, "left on");

            set(0);
            assert_eq!(one(&|| put(&publisher)).1, None, "set back, none");

            z_publisher_drop(z_publisher_move(&mut publisher));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }

    /// A put and a delete that state a time of their own, on a publisher not set to timestamp its
    /// writes, are answered `ZEXT_ERR_UNSUPPORTED` and reach nobody where the session's
    /// `entity-timestamp-opt-in` is `on`; on the same publisher set to timestamp them they are heard
    /// with the time they state, and refused again once it is set back. The CONTROLS are the
    /// publisher's put that states no time and the session's own put that states one, heard under the
    /// same policy, and every write on a session whose policy is `off`. Turned red by a door that
    /// does not ask the policy (`publisher_write`), one that does not ask what the publisher is set
    /// to, or one that asks the policy of a write that states no time or of the session's own put.
    #[cfg(feature = "config-policy")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the publisher stamps its writes with the host's wall clock, which the interpreter keeps from its run"
    )]
    fn a_timed_write_is_refused_by_a_publisher_not_set_to_stamp_where_stamping_is_opted_in() {
        use crate::result::ZEXT_ERR_UNSUPPORTED;
        for (policy, refused) in [(c"on", true), (c"off", false)] {
            let world = World::new();
            let heard = Mutex::new(Vec::<Stamped>::new());
            let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts null
            // and is let go before the frame ends.
            unsafe {
                let listener = open(&world, Z_CONFIG_LISTEN_KEY);
                let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
                assert_eq!(
                    z_closure_sample(&mut closure, Some(hear_stamp), None, ctx),
                    Z_OK
                );
                let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
                let at = key("demo/pubstamp/opted");
                assert_eq!(
                    z_declare_subscriber(
                        z_session_loan(&*listener),
                        &mut subscriber,
                        &at,
                        z_closure_sample_move(&mut closure),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                world.configure_next_open(move |config| {
                    // The config of the world's next open, loaned mutably.
                    let stated = crate::config_policy::zext_config_set_policy(
                        config,
                        c"entity-timestamp-opt-in".as_ptr(),
                        policy.as_ptr(),
                    );
                    assert_eq!(stated, Z_OK, "the test build's domain holds {policy:?}");
                });
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY);
                let zs = z_session_loan(&*dialler);
                let mut publisher: z_owned_publisher_t = core::mem::zeroed();
                assert_eq!(
                    z_declare_publisher(zs, &mut publisher, &at, core::ptr::null()),
                    Z_OK
                );
                until_heard(&world, "the first put", &publisher, || {
                    !heard.lock().expect("the list").is_empty()
                });
                world.turns_to_rest();
                let loaned = z_publisher_loan(&publisher);
                // The times of the samples heard of what `write` sent.
                let of = |write: &dyn Fn()| {
                    heard.lock().expect("the list").clear();
                    write();
                    world.turns_to_rest();
                    let heard = heard.lock().expect("the list");
                    heard.iter().map(|(_, stamp)| *stamp).collect::<Vec<_>>()
                };
                let mut stated = crate::pubsub::z_timestamp_t {
                    valid: true,
                    id: crate::zid::z_id_t { id: [7; 16] },
                    time: 42,
                };
                let stated = core::ptr::from_mut(&mut stated);
                let carried = [Some((42, [7; 16]))];
                let timed_put = || {
                    let mut options: crate::pubsub::z_publisher_put_options_t = core::mem::zeroed();
                    crate::pubsub::z_publisher_put_options_default(&mut options);
                    options.timestamp = stated;
                    let mut bytes: z_owned_bytes_t = core::mem::zeroed();
                    assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
                    z_publisher_put(loaned, z_bytes_move(&mut bytes), &options)
                };
                let timed_delete = || {
                    let mut options: crate::pubsub::z_publisher_delete_options_t =
                        core::mem::zeroed();
                    crate::pubsub::z_publisher_delete_options_default(&mut options);
                    options.timestamp = stated;
                    crate::pubsub::z_publisher_delete(loaned, &options)
                };
                // Both timed writes, as a publisher set to stamp or not answers them.
                let timed_writes = |refused: bool, when: &str| {
                    let writes: [(&str, &dyn Fn() -> crate::result::ZResult); 2] =
                        [("put", &timed_put), ("delete", &timed_delete)];
                    for (what, write) in writes {
                        let answer = if refused { ZEXT_ERR_UNSUPPORTED } else { Z_OK };
                        let times = of(&|| {
                            assert_eq!(write(), answer, "{policy:?}, {when}: the {what}");
                        });
                        let reached = if refused { &[][..] } else { &carried[..] };
                        assert_eq!(times, reached, "{policy:?}, {when}: the {what}");
                    }
                };
                let set = |on: u8| {
                    let change = zext_publisher_settings_t {
                        struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                        stated: ZEXT_QOS_TIMESTAMP,
                        is_timestamped: on,
                        ..zext_publisher_settings_t::default()
                    };
                    assert_eq!(zext_publisher_set_settings(loaned, &change), Z_OK);
                };
                timed_writes(refused, "as declared");
                assert_eq!(
                    of(&|| put(&publisher)),
                    [None],
                    "CONTROL, {policy:?}: a put that states no time"
                );
                let of_the_session = || {
                    let mut options: crate::pubsub::z_put_options_t = core::mem::zeroed();
                    crate::pubsub::z_put_options_default(&mut options);
                    options.timestamp = stated;
                    let mut bytes: z_owned_bytes_t = core::mem::zeroed();
                    assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
                    assert_eq!(
                        crate::z_put(zs, &at, z_bytes_move(&mut bytes), &options),
                        Z_OK
                    );
                };
                assert_eq!(
                    of(&of_the_session),
                    carried,
                    "CONTROL, {policy:?}: the session's own put"
                );
                set(1);
                timed_writes(false, "set to stamp");
                set(0);
                timed_writes(refused, "set back");
                z_publisher_drop(z_publisher_move(&mut publisher));
                z_subscriber_drop(z_subscriber_move(&mut subscriber));
                world.end([dialler, listener]);
            }
        }
    }

    /// A publisher takes matching listeners as it is declared, and refuses one, with a handle or in
    /// the background, from the change that says it takes none to the one that says it does: the
    /// closure let go of and no handle left. The listener it had stands, told of the subscriber
    /// that goes. Turned red by a door that does not read the setting
    /// (`z_publisher_declare_matching_listener`), a refusal that keeps the closure, or a change
    /// that lets go of the listeners there are.
    #[test]
    fn a_publisher_refuses_a_matching_listener_while_its_settings_say_so() {
        use crate::matching::{
            z_closure_matching_status, z_closure_matching_status_move, z_matching_listener_drop,
            z_matching_listener_move, z_matching_status_t, z_owned_closure_matching_status_t,
            z_owned_matching_listener_t, z_publisher_declare_background_matching_listener,
            z_publisher_declare_matching_listener,
        };
        use crate::result::ZEXT_ERR_POLICY_OFF;
        use core::sync::atomic::{AtomicUsize, Ordering};

        /// What one closure was told and how often it was let go of.
        #[derive(Default)]
        struct Told {
            matching: AtomicUsize,
            not: AtomicUsize,
            dropped: AtomicUsize,
        }
        unsafe extern "C" fn tell(status: *const z_matching_status_t, context: *mut c_void) {
            let told = &*context.cast::<Told>();
            if (*status).matching {
                told.matching.fetch_add(1, Ordering::SeqCst);
            } else {
                told.not.fetch_add(1, Ordering::SeqCst);
            }
        }
        unsafe extern "C" fn let_go(context: *mut c_void) {
            (*context.cast::<Told>())
                .dropped
                .fetch_add(1, Ordering::SeqCst);
        }
        unsafe fn closure(told: &Told) -> z_owned_closure_matching_status_t {
            let mut closure: z_owned_closure_matching_status_t = core::mem::zeroed();
            let context = core::ptr::from_ref(told).cast_mut().cast();
            assert_eq!(
                z_closure_matching_status(&mut closure, Some(tell), Some(let_go), context),
                Z_OK
            );
            closure
        }

        let world = World::new();
        let heard = Mutex::new(Vec::<(String, c_int)>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        let (first, refused, again) = (Told::default(), Told::default(), Told::default());
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listening = open(&world, Z_CONFIG_LISTEN_KEY);
            let mut hears: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut hears, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let at = key("demo/pubmatch/a");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listening),
                    &mut subscriber,
                    &at,
                    z_closure_sample_move(&mut hears),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY);
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(
                    z_session_loan(&*dialler),
                    &mut publisher,
                    &at,
                    core::ptr::null()
                ),
                Z_OK
            );
            let loaned = z_publisher_loan(&publisher);
            assert_eq!(read(&publisher).is_matching, 1, "as it is declared");
            let set = |takes: u8| {
                let change = zext_publisher_settings_t {
                    struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                    stated: ZEXT_QOS_MATCHING,
                    is_matching: takes,
                    ..zext_publisher_settings_t::default()
                };
                assert_eq!(zext_publisher_set_settings(loaned, &change), Z_OK);
                assert_eq!(read(&publisher).is_matching, takes);
            };

            let mut held = z_owned_matching_listener_t::null_value();
            let mut told = closure(&first);
            assert_eq!(
                z_publisher_declare_matching_listener(
                    loaned,
                    &mut held,
                    z_closure_matching_status_move(&mut told)
                ),
                Z_OK,
                "CONTROL: one is taken as the publisher is declared"
            );
            world.turns_until("the listener to be told of the subscriber", || {
                first.matching.load(Ordering::SeqCst) > 0
            });

            set(0);
            let mut slot = z_owned_matching_listener_t::null_value();
            let mut told = closure(&refused);
            assert_eq!(
                z_publisher_declare_matching_listener(
                    loaned,
                    &mut slot,
                    z_closure_matching_status_move(&mut told)
                ),
                ZEXT_ERR_POLICY_OFF
            );
            assert!(slot.handle.is_null(), "no handle of a refused listener");
            let mut told = closure(&refused);
            assert_eq!(
                z_publisher_declare_background_matching_listener(
                    loaned,
                    z_closure_matching_status_move(&mut told)
                ),
                ZEXT_ERR_POLICY_OFF
            );
            assert_eq!(refused.dropped.load(Ordering::SeqCst), 2, "each let go of");
            assert_eq!(first.dropped.load(Ordering::SeqCst), 0, "the first stands");
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.turns_until("the first listener to be told the subscriber went", || {
                first.not.load(Ordering::SeqCst) > 0
            });

            set(1);
            let mut told = closure(&again);
            assert_eq!(
                z_publisher_declare_background_matching_listener(
                    loaned,
                    z_closure_matching_status_move(&mut told)
                ),
                Z_OK
            );
            assert_eq!(refused.matching.load(Ordering::SeqCst), 0);

            z_matching_listener_drop(z_matching_listener_move(&mut held));
            z_publisher_drop(z_publisher_move(&mut publisher));
            world.end([dialler, listening]);
        }
        assert_eq!(first.dropped.load(Ordering::SeqCst), 1);
        assert_eq!(again.dropped.load(Ordering::SeqCst), 1);
    }

    /// Read from outside both sessions, at the program's transport under them, with the world's
    /// time standing still so no keep-alive is due: a live change of a publisher's priority sends
    /// nothing either way, while the same change made by undeclaring the publisher and declaring it
    /// again sends what the two cost. A put after the live change is the control that the
    /// transport counts what is sent, and is heard with the new priority. Turned red by a change of
    /// settings that tells the peer anything.
    #[test]
    fn a_live_settings_change_sends_nothing_where_declaring_again_does() {
        let world = World::new();
        let heard = Mutex::new(Vec::<(String, c_int)>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        let heard_with = |priority: c_int| {
            heard
                .lock()
                .expect("the list")
                .iter()
                .any(|(key, heard)| key == "demo/pubwire/a" && *heard == priority)
        };
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(&world, Z_CONFIG_LISTEN_KEY);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let all = key("demo/pubwire/**");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*listener),
                    &mut subscriber,
                    &all,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(&world, Z_CONFIG_CONNECT_KEY);
            let zs = z_session_loan(&*dialler);
            let mut options: z_publisher_options_t = core::mem::zeroed();
            z_publisher_options_default(&mut options);
            options.priority = 3;
            let at = key("demo/pubwire/a");
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(z_declare_publisher(zs, &mut publisher, &at, &options), Z_OK);
            until_heard(&world, "the declared priority", &publisher, || {
                heard_with(3)
            });
            // The bytes the transport carried since the last look, once the world rests.
            let settle = || {
                world.turns_to_rest();
                world.take_carried()
            };

            let _ = settle();
            let change = zext_publisher_settings_t {
                struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                stated: ZEXT_QOS_PRIORITY,
                priority: 6,
                ..zext_publisher_settings_t::default()
            };
            assert_eq!(
                zext_publisher_set_settings(z_publisher_loan(&publisher), &change),
                Z_OK
            );
            let live = settle();

            put(&publisher);
            let control = settle();

            z_publisher_drop(z_publisher_move(&mut publisher));
            options.priority = 6;
            assert_eq!(z_declare_publisher(zs, &mut publisher, &at, &options), Z_OK);
            let again = settle();

            assert_eq!(live, 0, "a live change of settings is silent on the link");
            assert_ne!(control, 0, "the transport counts what is sent");
            assert_ne!(
                again, 0,
                "declaring again tells the link the publisher's undeclaration and declaration"
            );
            until_heard(&world, "the changed priority", &publisher, || heard_with(6));

            z_publisher_drop(z_publisher_move(&mut publisher));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            world.end([dialler, listener]);
        }
    }
}
