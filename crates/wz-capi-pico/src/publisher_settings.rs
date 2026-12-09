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
//! settings before a change or wholly with those after it. The destination is read back and never
//! changed: it is what the publisher's write filter counts and its matching listeners report,
//! fixed when it is declared.

use crate::encoding_parts::{parts_of, zext_encoding_parts_t};
use crate::locality::z_locality_t;
use crate::publication::{QosBytes, StatedQos, QOS_KNOWN};
use crate::pubsub::{publisher_at, z_loaned_publisher_t, QosLevels};
use crate::result::{
    ZResult, ZEXT_ERR_NOT_FOUND, ZEXT_ERR_UNSUPPORTED, Z_EINVAL, Z_ERR_NULL, Z_OK,
};
use crate::sized::{Out, SizedOut};
use wz_session_core::locality::Locality;
use wz_session_core::qos::CongestionControl;
use wz_session_core::reliability::Reliability;

/// The `allowed_destination` member is stated.
pub const ZEXT_QOS_DESTINATION: u32 = 1 << 4;

/// Every bit of `stated` this library has a member for.
const SETTINGS_KNOWN: u32 = QOS_KNOWN | ZEXT_QOS_DESTINATION;

/// A publisher's settings, as `zext_publisher_get_settings` writes them and
/// `zext_publisher_set_settings` reads them, in a struct the program sized (`crate::sized`,
/// `crate::sized_in`). The members are bytes holding the values of zenoh-pico's enums, as wide on
/// every target, and `is_express` is a byte, since a byte of a program's `bool` that is neither 0
/// nor 1 is no Rust `bool`. `reserved` is zero; it keeps the struct free of padding on every
/// target, so a member a later library adds lies past the bytes of this one.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct zext_publisher_settings_t {
    /// The bytes of the struct the program was compiled with; the read sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The `ZEXT_QOS_*` bits of the members below that are stated: all of them as read, those to
    /// change as handed to the change.
    pub stated: u32,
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
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_publisher_settings_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: nothing
// stated.
unsafe impl crate::sized_in::SizedIn for zext_publisher_settings_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The settings `levels` are, every member stated. The bytes are zenoh-pico's values: a
/// congestion control of `Z_CONGESTION_CONTROL_DROP` (0) or `Z_CONGESTION_CONTROL_BLOCK` (1), or
/// zenoh's block-first (2), which no pico publisher is declared or changed with; a priority's wire
/// value, which pico's `z_priority_t` is; `Z_RELIABILITY_RELIABLE` (0) or
/// `Z_RELIABILITY_BEST_EFFORT` (1), the inverse of wz's order; and a locality, whose values pico's
/// agree with.
fn settings_of(levels: QosLevels) -> zext_publisher_settings_t {
    zext_publisher_settings_t {
        struct_size: 0,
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
    }
}

/// What `settings` make of `levels`, the levels a publisher sends with: the members they state
/// laid over them, or the code they answer. `ZEXT_ERR_UNSUPPORTED` for a bit of `stated` this
/// library has no member for, a reserved byte that is not zero, or a destination other than the
/// publisher's; `Z_EINVAL` for a value a member's zenoh-pico enum does not name.
fn changed(settings: &zext_publisher_settings_t, levels: QosLevels) -> Result<QosLevels, ZResult> {
    if settings.reserved != [0; 7] {
        return Err(ZEXT_ERR_UNSUPPORTED);
    }
    let qos = StatedQos::of(
        QosBytes {
            stated: settings.stated,
            congestion_control: settings.congestion_control,
            priority: settings.priority,
            reliability: settings.reliability,
            is_express: settings.is_express,
        },
        SETTINGS_KNOWN,
    )?;
    if settings.stated & ZEXT_QOS_DESTINATION != 0 {
        let destination = match z_locality_t::from(settings.allowed_destination) {
            crate::locality::Z_LOCALITY_ANY => Locality::Any,
            crate::locality::Z_LOCALITY_SESSION_LOCAL => Locality::SessionLocal,
            crate::locality::Z_LOCALITY_REMOTE => Locality::Remote,
            _ => return Err(Z_EINVAL),
        };
        // The write filter counts, and the matching listeners report, the reach the publisher
        // was declared with; a destination that moved under them would make both lie.
        if destination != levels.destination {
            return Err(ZEXT_ERR_UNSUPPORTED);
        }
    }
    Ok(qos.laid_over(levels))
}

/// Write the settings `publisher` sends with into `out`, every member stated: its congestion
/// control, priority, reliability, express flag and destination, as a change last left them.
/// `Z_OK`; `Z_ERR_NULL` for a null `publisher` or `out`; `Z_EINVAL` for a `struct_size` short of
/// the struct, nothing written.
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
        let Some(handle) = (unsafe { publisher_at(publisher.cast()) }) else {
            return Z_ERR_NULL;
        };
        // SAFETY: the caller's.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        out.put(&settings_of(handle.levels()));
        Z_OK
    })
}

/// Change the members `settings` states of the settings `publisher` sends with, from its next
/// write on; a write in flight on another thread is sent wholly with the settings before or wholly
/// with those after. A destination is taken only as the one the publisher has. Refused, the
/// publisher left as it was: `Z_ERR_NULL` for a null `publisher` or `settings`; `Z_EINVAL` for
/// a `struct_size` short of the struct or a value a member's enum does not name;
/// `ZEXT_ERR_UNSUPPORTED` for a member this library does not have (a bit of `stated`, a reserved
/// byte or a byte past its struct that is not zero) and for a destination other than the
/// publisher's.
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
        let Some(handle) = (unsafe { publisher_at(publisher.cast()) }) else {
            return Z_ERR_NULL;
        };
        // SAFETY: the caller's.
        let settings = match unsafe { crate::sized_in::read_in(settings) } {
            Ok(settings) => settings,
            Err(code) => return code,
        };
        handle
            .change_levels(|levels| changed(&settings, levels))
            .map_or_else(|code| code, |()| Z_OK)
    })
}

/// Write the parts of the encoding `publisher` was declared with into `out`, as
/// `zext_encoding_get_parts` writes an encoding's: the text of its id in the library's table and
/// its schema where the publisher keeps it, valid while the publisher stands. `Z_OK`; `Z_ERR_NULL`
/// for a null `publisher` or `out`; `Z_EINVAL` for a `struct_size` short of the struct;
/// `ZEXT_ERR_NOT_FOUND` for a publisher declared with no encoding. Nothing is written when refused.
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
        let Some(handle) = (unsafe { publisher_at(publisher.cast()) }) else {
            return Z_ERR_NULL;
        };
        // SAFETY: the caller's.
        let out = match unsafe { Out::of(out) } {
            Ok(out) => out,
            Err(code) => return code,
        };
        match handle.declared_encoding() {
            Some(encoding) => {
                out.put(&parts_of(encoding.packed_id, encoding.schema));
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

    fn stating(stated: u32) -> zext_publisher_settings_t {
        zext_publisher_settings_t {
            struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
            stated,
            ..settings_of(levels())
        }
    }

    /// The struct has no padding on this target: its members' bytes add up to its size. Turned
    /// red by a member added or resized without the reserved bytes moving with it.
    #[test]
    fn the_settings_have_no_padding() {
        let members = core::mem::size_of::<usize>() + 4 + 5 + 7;
        assert_eq!(core::mem::size_of::<zext_publisher_settings_t>(), members);
    }

    /// The bytes read back are zenoh-pico's values, every member stated. Turned red by a
    /// reliability written in wz's order, or a member left unstated.
    #[test]
    fn the_settings_read_as_pico_values() {
        let read = settings_of(QosLevels {
            congestion_control: CongestionControl::Block,
            priority: Priority::InteractiveLow,
            is_express: true,
            reliability: Reliability::BestEffort,
            destination: Locality::SessionLocal,
        });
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
        assert_eq!(
            z_locality_t::from(read.allowed_destination),
            crate::locality::Z_LOCALITY_SESSION_LOCAL
        );
        let plain = settings_of(levels());
        assert_eq!(
            crate::c_enum::PicoEnum::from(plain.congestion_control),
            crate::qos::Z_CONGESTION_CONTROL_DROP
        );
        assert_eq!(
            crate::c_enum::PicoEnum::from(plain.reliability),
            crate::pubsub::Z_RELIABILITY_RELIABLE
        );
        assert_eq!(plain.is_express, 0);
        assert_eq!(plain.reserved, [0; 7]);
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
        let changed_levels = changed(&settings, levels()).expect("taken");
        assert_eq!(
            changed_levels,
            QosLevels {
                priority: Priority::from_wire(6),
                is_express: true,
                ..levels()
            }
        );
        let mut settings = stating(ZEXT_QOS_CONGESTION_CONTROL | ZEXT_QOS_RELIABILITY);
        settings.congestion_control = 1;
        settings.reliability = 1;
        assert_eq!(
            changed(&settings, levels()),
            Ok(QosLevels {
                congestion_control: CongestionControl::Block,
                reliability: Reliability::BestEffort,
                ..levels()
            })
        );
        assert_eq!(
            changed(&settings_of(levels()), levels()),
            Ok(levels()),
            "the settings read back are taken as they are"
        );
    }

    /// Refused changes: a bit or a reserved byte this library does not have, a value no enum
    /// names, a destination other than the publisher's. Turned red by a change that takes any of
    /// them.
    #[test]
    fn a_change_refuses_what_it_cannot_take() {
        let base = levels();
        assert_eq!(
            changed(&stating(1 << 5), base),
            Err(ZEXT_ERR_UNSUPPORTED),
            "a bit past the members"
        );
        let mut reserved = stating(0);
        reserved.reserved[6] = 1;
        assert_eq!(changed(&reserved, base), Err(ZEXT_ERR_UNSUPPORTED));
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
            assert_eq!(changed(&settings, base), Err(Z_EINVAL), "{settings:?}");
        }
        for other in [Locality::Any, Locality::SessionLocal] {
            let mut settings = stating(ZEXT_QOS_DESTINATION);
            settings.allowed_destination = other as u8;
            assert_eq!(
                changed(&settings, base),
                Err(ZEXT_ERR_UNSUPPORTED),
                "a destination other than the publisher's"
            );
        }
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

#[cfg(all(test, feature = "peer", feature = "config-limits"))]
mod sessions {
    use core::ffi::{c_int, c_void};
    use std::ffi::CString;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use wz_host_test_support::stream_relay::StreamRelay;

    use super::*;
    use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t};
    use crate::encoding::{z_encoding_from_str, z_encoding_move, z_owned_encoding_t};
    use crate::publication::{ZEXT_QOS_EXPRESS, ZEXT_QOS_PRIORITY};
    use crate::{
        z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
        z_config_default, z_config_loan_mut, z_config_move, z_declare_publisher,
        z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_closure_sample_t,
        z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_owned_subscriber_t,
        z_publisher_drop, z_publisher_loan, z_publisher_move, z_publisher_options_default,
        z_publisher_options_t, z_publisher_put, z_sample_keyexpr, z_sample_priority,
        z_session_drop, z_session_loan, z_session_loan_mut, z_session_move, z_subscriber_drop,
        z_subscriber_move, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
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

    /// A session opened from a config that names `locator` under `key`, with room for a
    /// subscriber and two publishers.
    unsafe fn open(key: u8, locator: &str) -> z_owned_session_t {
        let locator = CString::new(locator).expect("a locator");
        let mut config: z_owned_config_t = core::mem::zeroed();
        assert_eq!(z_config_default(&mut config), Z_OK);
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut config), key, locator.as_ptr()),
            Z_OK
        );
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut config),
                crate::config_limits::ZEXT_CONFIG_LIMITS_KEY,
                c"MAX_SUBSCRIPTIONS=4,MAX_PUBLISHERS=2,MAX_DECLARED_KEYEXPRS=8".as_ptr(),
            ),
            Z_OK
        );
        let mut session: z_owned_session_t = core::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut config), core::ptr::null()),
            Z_OK
        );
        session
    }

    unsafe fn close(mut session: z_owned_session_t) {
        z_close(z_session_loan_mut(&mut session), core::ptr::null());
        z_session_drop(z_session_move(&mut session));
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

    /// Wait until `done`, putting through `publisher` before each look, for at most ten seconds.
    unsafe fn until_heard(
        what: &str,
        publisher: &z_owned_publisher_t,
        mut done: impl FnMut() -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            put(publisher);
            if done() {
                return;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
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
        }
    }

    /// A publisher declared with priority 3 is heard with it, reads it back, and once changed to
    /// 6 is heard with 6 on its next bare put, its other settings as they were; refused changes
    /// leave it as it is, and the settings read back are taken whole. A publisher declared with
    /// an encoding reads it as its parts, the schema where the publisher keeps it, and one
    /// declared with none answers `ZEXT_ERR_NOT_FOUND`, nothing written. The bare put goes the plain
    /// way the filter's row keeps, worked out from priority 3: turned red by a change that leaves
    /// that plain form standing (`PlainPublisher::change_levels`'s `keep_plain`), or one that
    /// stores nothing.
    #[test]
    fn a_publisher_is_heard_with_the_settings_it_was_changed_to() {
        let locator = format!("tcp/127.0.0.1:{}", wz_host_test_support::free_port());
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
            let listener = open(Z_CONFIG_LISTEN_KEY, &locator);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let all = key("demo/pubset/**");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&listener),
                    &mut subscriber,
                    &all,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let dialler = open(Z_CONFIG_CONNECT_KEY, &locator);
            let zs = z_session_loan(&dialler);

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
            until_heard("the declared priority", &publisher, || heard_with(3));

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
            until_heard("the changed priority", &publisher, || heard_with(6));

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
            change.stated = ZEXT_QOS_PRIORITY | 1 << 5;
            assert_eq!(
                zext_publisher_set_settings(loaned, &change),
                ZEXT_ERR_UNSUPPORTED
            );
            let mut moved = changed;
            moved.allowed_destination = if changed.allowed_destination == Locality::Any as u8 {
                Locality::Remote as u8
            } else {
                Locality::Any as u8
            };
            assert_eq!(
                zext_publisher_set_settings(loaned, &moved),
                ZEXT_ERR_UNSUPPORTED,
                "a destination other than the publisher's"
            );
            assert_eq!(
                zext_publisher_set_settings(loaned, core::ptr::null()),
                Z_ERR_NULL
            );
            assert_eq!(read(&publisher), changed, "every refusal left it as it was");
            assert_eq!(
                zext_publisher_set_settings(loaned, &changed),
                Z_OK,
                "the settings read back are taken whole"
            );
            crate::sized_in::the_size_rule_holds(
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

            z_publisher_drop(z_publisher_move(&mut with_encoding));
            z_publisher_drop(z_publisher_move(&mut publisher));
            close(dialler);
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            close(listener);
        }
    }

    /// zenoh's framing on a stream link: each batch after its length, two bytes little-endian.
    /// The transport id of each batch's first message, and the bytes the batch took on the link.
    fn batches(mut stream: &[u8]) -> Vec<(u8, usize)> {
        let mut out = Vec::new();
        while let [low, high, rest @ ..] = stream {
            let len = usize::from(u16::from_le_bytes([*low, *high]));
            assert!(
                rest.len() >= len,
                "a batch cut short: an offset is not a batch's end"
            );
            // The id is the low five bits of a transport message's header.
            out.push((rest.first().map_or(0, |header| header & 0x1f), len + 2));
            stream = &rest[len..];
        }
        assert!(
            stream.is_empty(),
            "a length cut short: an offset is not a batch's end"
        );
        out
    }

    /// The bytes of the batches other than keep-alives that the link carried between two offsets
    /// of the relay, the dialler's and then the listener's.
    fn spoken(relay: &StreamRelay, from: (usize, usize), to: (usize, usize)) -> (usize, usize) {
        let (up, down) = relay.between(from, to);
        let said = |stream: &[u8]| -> usize {
            batches(stream)
                .into_iter()
                .filter(|(id, _)| *id != wz_session_core::wire_const::T_MID_KEEP_ALIVE)
                .map(|(_, bytes)| bytes)
                .sum()
        };
        (said(&up), said(&down))
    }

    /// Read from outside both sessions, at a relay on the link between them: a live change of a
    /// publisher's priority sends nothing either way, while the same change made by undeclaring
    /// the publisher and declaring it again sends what the two cost. A put after the live change
    /// is the control that the relay counts what the dialler sends, and is heard with the new
    /// priority. Turned red by a change of settings that tells the peer anything.
    #[test]
    fn a_live_settings_change_sends_nothing_where_declaring_again_does() {
        let listen_port = wz_host_test_support::free_port();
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
            let listener = open(Z_CONFIG_LISTEN_KEY, &format!("tcp/127.0.0.1:{listen_port}"));
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let all = key("demo/pubwire/**");
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&listener),
                    &mut subscriber,
                    &all,
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let relay = StreamRelay::start(listen_port);
            let dialler = open(
                Z_CONFIG_CONNECT_KEY,
                &format!("tcp/127.0.0.1:{}", relay.port()),
            );
            let zs = z_session_loan(&dialler);
            let mut options: z_publisher_options_t = core::mem::zeroed();
            z_publisher_options_default(&mut options);
            options.priority = 3;
            let at = key("demo/pubwire/a");
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(z_declare_publisher(zs, &mut publisher, &at, &options), Z_OK);
            until_heard("the declared priority", &publisher, || heard_with(3));
            let settle = || relay.settled(Duration::from_millis(300), Duration::from_secs(10));

            let before = settle();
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
            let changed = settle();
            let live = spoken(&relay, before, changed);

            put(&publisher);
            let sent = settle();
            let control = spoken(&relay, changed, sent);

            z_publisher_drop(z_publisher_move(&mut publisher));
            options.priority = 6;
            assert_eq!(z_declare_publisher(zs, &mut publisher, &at, &options), Z_OK);
            let declared = settle();
            let again = spoken(&relay, sent, declared);
            std::eprintln!(
                "bytes on the link, dialler then listener: live change {live:?}, \
                 one put {control:?}, undeclared and declared again {again:?}"
            );

            assert_eq!(
                live,
                (0, 0),
                "a live change of settings is silent on the link"
            );
            assert_ne!(control.0, 0, "the relay counts what the dialler sends");
            assert_ne!(
                again.0, 0,
                "declaring again tells the link the publisher's undeclaration and declaration"
            );
            until_heard("the changed priority", &publisher, || heard_with(6));

            z_publisher_drop(z_publisher_move(&mut publisher));
            close(dialler);
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            close(listener);
        }
    }
}
