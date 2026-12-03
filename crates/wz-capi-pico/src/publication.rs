// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one write states beside upstream's options, and what became of it: the doors `zext_put`,
//! `zext_delete`, `zext_publisher_put` and `zext_publisher_delete` of the `publication-options`
//! capability (`docs/design/zext-publication-options.md`, section 1).
//!
//! Each door is its upstream twin with one sized struct beside the upstream options
//! (`zext_publication_options_t`, read as `crate::sized_in` reads one): a QoS laid over the write's
//! for this write only, an attachment on a delete, the one node the write goes to, and a report of
//! what became of it. The bodies the twins share take the statements as `WriteStatements`, which
//! every upstream door hands as `WriteStatements::none` and which a build without the capability
//! keeps no byte of.
//!
//! A destination is admitted on a session's write by that session's `targeted-publication`
//! policy (`ZEXT_ERR_POLICY_OFF` while it is off). A publisher's write states none: a publisher's
//! reach is what its write filter counts and its matching listeners report, fixed when it is
//! declared, and its write is refused one with `ZEXT_ERR_UNSUPPORTED`. The node a publisher is
//! for is stated as it is declared (`zext_declare_publisher`, `zext_publisher_declare_options_t`)
//! and admitted by the same policy; it is the publisher's for its life, as its locality is.

use wz_session_core::policy::SessionPolicy;
use wz_session_core::publish_options::PublishOptions;

use crate::result::ZResult;

#[cfg(feature = "publication-options")]
use core::cell::Cell;

#[cfg(feature = "publication-options")]
use wz_capi_port::FanoutError;
#[cfg(feature = "publication-options")]
use wz_session_core::peer_target::PeerTargetError;
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
use wz_session_core::qos::{CongestionControl, Priority};
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
use wz_session_core::reliability::Reliability;
#[cfg(feature = "publication-options")]
use wz_session_core::session_zid::SessionZid;

#[cfg(feature = "publication-options")]
use crate::abi::z_moved_bytes_t;
#[cfg(feature = "publication-options")]
use crate::pubsub::MovedBytes;
#[cfg(feature = "publication-options")]
use crate::result::{ZEXT_ERR_POLICY_OFF, Z_ERR_INVALID, Z_ERR_NULL, Z_OK};
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
use crate::result::{ZEXT_ERR_UNSUPPORTED, Z_EINVAL};
#[cfg(feature = "publication-options")]
use crate::sized::{Out, SizedOut};
#[cfg(feature = "publication-options")]
use crate::zid::z_id_t;

/// What became of a write, as its report states it.
#[cfg(feature = "publication-options")]
pub type zext_send_outcome_t = u8;
/// Handed to the links it may reach (and to the session's own subscribers).
#[cfg(feature = "publication-options")]
pub const ZEXT_SEND_SENT: zext_send_outcome_t = 0;
/// Its publisher's write filter held it back, nothing matching it; the door answers `Z_OK`.
#[cfg(feature = "publication-options")]
pub const ZEXT_SEND_HELD_BACK: zext_send_outcome_t = 1;
/// Addressed to a node no established link reached when the write was made: nothing was sent, and
/// the door answers `Z_OK`.
#[cfg(feature = "publication-options")]
pub const ZEXT_SEND_NO_ROUTE: zext_send_outcome_t = 2;
/// Dropped for congestion, as the code the door answers says.
#[cfg(feature = "publication-options")]
pub const ZEXT_SEND_DROPPED: zext_send_outcome_t = 3;
/// Refused, as the code the door answers says; nothing was sent.
#[cfg(feature = "publication-options")]
pub const ZEXT_SEND_REFUSED: zext_send_outcome_t = 4;

/// The congestion control member is stated.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
pub const ZEXT_QOS_CONGESTION_CONTROL: u32 = 1 << 0;
/// The priority member is stated.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
pub const ZEXT_QOS_PRIORITY: u32 = 1 << 1;
/// The express member is stated.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
pub const ZEXT_QOS_EXPRESS: u32 = 1 << 2;
/// The reliability member is stated.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
pub const ZEXT_QOS_RELIABILITY: u32 = 1 << 3;
/// Every bit of `qos_stated` this library has a member for.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
pub(crate) const QOS_KNOWN: u32 =
    ZEXT_QOS_CONGESTION_CONTROL | ZEXT_QOS_PRIORITY | ZEXT_QOS_EXPRESS | ZEXT_QOS_RELIABILITY;

/// What became of one write, written into a struct the program sized (`crate::sized`) before the
/// door returns. `reserved` is written zero; it keeps the struct free of padding on every target,
/// so a member a later library adds lies past the bytes of this one.
#[cfg(feature = "publication-options")]
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_send_report_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// What became of the write (`ZEXT_SEND_*`).
    pub outcome: zext_send_outcome_t,
    /// Zero.
    pub reserved: [u8; 7],
}

// SAFETY: `#[repr(C)]`, `struct_size` first.
#[cfg(feature = "publication-options")]
unsafe impl SizedOut for zext_send_report_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// What a write states beside its upstream options, read from a struct the program sized
/// (`crate::sized_in`). Every member's zero is its absent value: nothing stated, no attachment, no
/// destination, no report. The QoS members are bytes holding the values of zenoh-pico's enums, as
/// wide on every target, and `is_express` is read as a byte, since a byte of a program's `bool`
/// that is neither 0 nor 1 is no Rust `bool`.
#[cfg(feature = "publication-options")]
#[repr(C)]
pub struct zext_publication_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The `ZEXT_QOS_*` bits of the members below the write states.
    pub qos_stated: u32,
    /// A `z_congestion_control_t` value.
    pub congestion_control: u8,
    /// A `z_priority_t` value.
    pub priority: u8,
    /// A `z_reliability_t` value.
    pub reliability: u8,
    /// Whether the write is express; not zero is true.
    pub is_express: u8,
    /// An attachment the write carries, MOVED in and spent whenever the struct is read.
    pub attachment: *mut z_moved_bytes_t,
    /// The one node the write goes to, BORROWED for the call; null for every node.
    pub destination: *const z_id_t,
    /// Where what became of the write is written before the door returns; null for no report.
    pub report: *mut zext_send_report_t,
}

#[cfg(feature = "publication-options")]
impl Default for zext_publication_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            qos_stated: 0,
            congestion_control: 0,
            priority: 0,
            reliability: 0,
            is_express: 0,
            attachment: core::ptr::null_mut(),
            destination: core::ptr::null(),
            report: core::ptr::null_mut(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: nothing
// stated and null pointers.
#[cfg(feature = "publication-options")]
unsafe impl crate::sized_in::SizedIn for zext_publication_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The QoS a write or a publisher's settings state, each member `None` where nothing is stated.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StatedQos {
    congestion_control: Option<CongestionControl>,
    priority: Option<Priority>,
    is_express: Option<bool>,
    reliability: Option<Reliability>,
}

/// The QoS members of a struct a program sized, as the bytes it holds them in: the values of
/// zenoh-pico's enums, and a byte for a `bool`.
#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct QosBytes {
    /// The `ZEXT_QOS_*` bits of the members stated.
    pub(crate) stated: u32,
    pub(crate) congestion_control: u8,
    pub(crate) priority: u8,
    pub(crate) reliability: u8,
    pub(crate) is_express: u8,
}

#[cfg(any(feature = "publication-options", feature = "publisher-settings"))]
impl StatedQos {
    /// The members `bytes` states, or the code a stated one answers: `ZEXT_ERR_UNSUPPORTED` for a
    /// bit outside `known`, the bits the struct has a member for, and `Z_EINVAL` for a value the
    /// member's zenoh-pico enum does not name. Bits of `known` past [`QOS_KNOWN`] are the
    /// caller's to read.
    pub(crate) fn of(bytes: QosBytes, known: u32) -> Result<Self, ZResult> {
        let stated = bytes.stated;
        if stated & !known != 0 {
            return Err(ZEXT_ERR_UNSUPPORTED);
        }
        let named = |bit: u32| stated & bit != 0;
        let congestion_control = if named(ZEXT_QOS_CONGESTION_CONTROL) {
            Some(
                match crate::c_enum::PicoEnum::from(bytes.congestion_control) {
                    crate::qos::Z_CONGESTION_CONTROL_DROP => CongestionControl::Drop,
                    crate::qos::Z_CONGESTION_CONTROL_BLOCK => CongestionControl::Block,
                    _ => return Err(Z_EINVAL),
                },
            )
        } else {
            None
        };
        // zenoh-pico's priorities are 1 (real time) to 7 (background); 0 is zenoh's own control
        // traffic, which no C option names.
        let priority = if named(ZEXT_QOS_PRIORITY) {
            match bytes.priority {
                1..=7 => Some(Priority::from_wire(bytes.priority)),
                _ => return Err(Z_EINVAL),
            }
        } else {
            None
        };
        let reliability = if named(ZEXT_QOS_RELIABILITY) {
            Some(match crate::c_enum::PicoEnum::from(bytes.reliability) {
                crate::pubsub::Z_RELIABILITY_RELIABLE => Reliability::Reliable,
                crate::pubsub::Z_RELIABILITY_BEST_EFFORT => Reliability::BestEffort,
                _ => return Err(Z_EINVAL),
            })
        } else {
            None
        };
        Ok(Self {
            congestion_control,
            priority,
            is_express: named(ZEXT_QOS_EXPRESS).then_some(bytes.is_express != 0),
            reliability,
        })
    }

    /// Lay the stated members over `opts`, where they lie, the others left as they are.
    #[cfg(feature = "publication-options")]
    fn apply(self, opts: &mut PublishOptions<'_>) {
        if let Some(congestion_control) = self.congestion_control {
            opts.set_congestion_control(congestion_control);
        }
        if let Some(priority) = self.priority {
            opts.set_priority(priority);
        }
        if let Some(is_express) = self.is_express {
            opts.set_express(is_express);
        }
        if let Some(reliability) = self.reliability {
            opts.reliability = reliability;
        }
    }

    /// `levels` with the stated members laid over them, the others as they were.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn laid_over(self, levels: crate::pubsub::QosLevels) -> crate::pubsub::QosLevels {
        crate::pubsub::QosLevels {
            congestion_control: self.congestion_control.unwrap_or(levels.congestion_control),
            priority: self.priority.unwrap_or(levels.priority),
            is_express: self.is_express.unwrap_or(levels.is_express),
            reliability: self.reliability.unwrap_or(levels.reliability),
            destination: levels.destination,
        }
    }

    /// Whether any member is stated.
    #[cfg(feature = "publication-options")]
    fn any(self) -> bool {
        self != Self::default()
    }
}

/// What the program's options state, read and checked.
#[cfg(feature = "publication-options")]
struct Stated {
    qos: StatedQos,
    /// The node the write goes to alone.
    destination: Option<SessionZid>,
}

/// The node `id` names, as the wire carries an identity, with its trailing zero bytes cut:
/// `Z_ERR_INVALID` for an id of no non-zero byte, which names no node.
#[cfg(feature = "publication-options")]
fn node_of(id: &z_id_t) -> Result<SessionZid, ZResult> {
    let mut bytes = id.id.as_slice();
    while let [kept @ .., 0] = bytes {
        bytes = kept;
    }
    SessionZid::new(bytes).map_err(|_| Z_ERR_INVALID)
}

/// The code a target refused by the session's policy answers: `ZEXT_ERR_POLICY_OFF` while the
/// policy is off, `Z_ERR_INVALID` for an identity of no node's shape.
#[cfg(feature = "publication-options")]
const fn target_refusal(refused: PeerTargetError) -> ZResult {
    match refused {
        PeerTargetError::PolicyOff => ZEXT_ERR_POLICY_OFF,
        PeerTargetError::Empty | PeerTargetError::TooLong(_) => Z_ERR_INVALID,
    }
}

/// Whether an established link of `engine`'s session reaches the node `node` names: the test a
/// write addressed to it is reported `ZEXT_SEND_NO_ROUTE` by, made as the write is.
#[cfg(feature = "publication-options")]
pub(crate) fn reaches<E: wz_capi_port::SessionEngine + ?Sized>(engine: &E, node: &[u8]) -> bool {
    let mut reached = false;
    wz_capi_port::each_peer(engine, |peer| {
        reached |= wz_session_core::peer_target::names_node(node, peer.zid.as_slice());
    });
    reached
}

/// What one write states beside its upstream options, as a door read them, and where what became
/// of it is reported: what the bodies the doors share with their upstream twins take. Every
/// upstream door hands [`Self::none`]. The attachment it was handed is its own, let go with it.
pub(crate) struct WriteStatements {
    /// What the program stated, or the code its reading answered.
    #[cfg(feature = "publication-options")]
    stated: Result<Stated, ZResult>,
    /// The attachment the program moved in, spent whenever its struct was read.
    #[cfg(feature = "publication-options")]
    attachment: Option<MovedBytes>,
    /// The program's report.
    #[cfg(feature = "publication-options")]
    report: Option<Out<zext_send_report_t>>,
    /// What became of the write, once the body knows it.
    #[cfg(feature = "publication-options")]
    outcome: Cell<Option<zext_send_outcome_t>>,
}

impl WriteStatements {
    /// Nothing stated: what every upstream door hands.
    pub(crate) const fn none() -> Self {
        Self {
            #[cfg(feature = "publication-options")]
            stated: Ok(Stated {
                qos: StatedQos {
                    congestion_control: None,
                    priority: None,
                    is_express: None,
                    reliability: None,
                },
                destination: None,
            }),
            #[cfg(feature = "publication-options")]
            attachment: None,
            #[cfg(feature = "publication-options")]
            report: None,
            #[cfg(feature = "publication-options")]
            outcome: Cell::new(None),
        }
    }

    /// The program's options at `at`, read under the sized-struct rule: nothing stated for a null
    /// `at`, the upstream twin's call. The moved attachment is spent whenever the struct is read,
    /// one longer than this build's included; a struct short of its base is not read, and its
    /// attachment stays the program's. A refusal is kept as the code the write answers once what
    /// it moved in is spent ([`Self::admitted`]).
    ///
    /// # Safety
    /// `at` is null or a struct of `struct_size` readable bytes whose attachment is null or a
    /// valid moved payload, its destination null or a readable id, and its report null or a
    /// struct of `struct_size` writable bytes.
    #[cfg(feature = "publication-options")]
    pub(crate) unsafe fn read(at: *const zext_publication_options_t) -> Self {
        if at.is_null() {
            return Self::none();
        }
        // SAFETY: the caller's.
        match unsafe { crate::sized_in::read_in(at) } {
            // SAFETY: the caller's, for the members the struct holds.
            Ok(options) => unsafe { Self::members(&options, true) },
            // Longer than this build's struct, with a byte set past it: this build's bytes are
            // readable, and what they move in is spent as a read struct's is.
            // SAFETY: the struct is longer than this build's, so this build's bytes are readable;
            // the members they hold are the caller's.
            Err(ZEXT_ERR_UNSUPPORTED) => unsafe { Self::members(&at.read_unaligned(), false) },
            Err(code) => Self {
                stated: Err(code),
                ..Self::none()
            },
        }
    }

    /// The members of `options`, a struct the program sized and [`Self::read`] read: its
    /// attachment, spent, and its report whatever else it holds; what it states where `whole`,
    /// the struct being this build's or one whose bytes past this build's are zero, and
    /// `ZEXT_ERR_UNSUPPORTED` where it is longer with a byte set past them, a statement this build
    /// cannot read. A report shorter than its base refuses the write with the code it answers.
    ///
    /// # Safety
    /// `options`' attachment is null or a valid moved payload, its destination null or a readable
    /// id, and its report null or a struct of `struct_size` writable bytes.
    #[cfg(feature = "publication-options")]
    unsafe fn members(options: &zext_publication_options_t, whole: bool) -> Self {
        // SAFETY: the caller's: a moved payload or null.
        let attachment = unsafe { crate::pubsub::read_moved_bytes(options.attachment) };
        let report = if options.report.is_null() {
            Ok(None)
        } else {
            // SAFETY: the caller's: a report of `struct_size` writable bytes.
            unsafe { Out::of(options.report) }.map(Some)
        };
        let (report, refused) = match report {
            Ok(report) => (report, None),
            Err(code) => (None, Some(code)),
        };
        let stated = match (whole, refused) {
            (false, _) => Err(ZEXT_ERR_UNSUPPORTED),
            (true, Some(code)) => Err(code),
            (true, None) => StatedQos::of(
                QosBytes {
                    stated: options.qos_stated,
                    congestion_control: options.congestion_control,
                    priority: options.priority,
                    reliability: options.reliability,
                    is_express: options.is_express,
                },
                QOS_KNOWN,
            )
            .and_then(|qos| {
                // SAFETY: the caller's: a readable id or null.
                let destination = match unsafe { options.destination.as_ref() } {
                    Some(id) => Some(node_of(id)?),
                    None => None,
                };
                Ok(Stated { qos, destination })
            }),
        };
        Self {
            stated,
            attachment,
            report,
            outcome: Cell::new(None),
        }
    }

    /// Whether the write is made as its options state it, or the code it answers, read once what
    /// it moved in is spent: the code its reading answered; `Z_EINVAL` for an attachment stated
    /// both here and in `opts`, the upstream options the write folded; and for a destination,
    /// `ZEXT_ERR_POLICY_OFF` while `policy`, the snapshot of the session written on, has its
    /// `targeted-publication` off, and `ZEXT_ERR_UNSUPPORTED` on a publisher's write (`None`).
    pub(crate) fn admitted(
        &self,
        opts: Option<&PublishOptions<'_>>,
        policy: Option<&SessionPolicy>,
    ) -> Result<(), ZResult> {
        #[cfg(feature = "publication-options")]
        {
            let stated = self.stated.as_ref().map_err(|code| *code)?;
            if self.attachment.is_some() && opts.is_some_and(|opts| opts.attachment.is_some()) {
                return Err(Z_EINVAL);
            }
            if let Some(node) = &stated.destination {
                let policy = policy.ok_or(ZEXT_ERR_UNSUPPORTED)?;
                wz_session_core::peer_target::admit_publication_by(Some(node.as_slice()), policy)
                    .map_err(target_refusal)?;
            }
            Ok(())
        }
        #[cfg(not(feature = "publication-options"))]
        {
            let _ = (self, opts, policy);
            Ok(())
        }
    }

    /// Lay what the write states over `opts`, where they lie: its QoS over theirs, its attachment,
    /// its destination. Once [`Self::admitted`] admitted it.
    pub(crate) fn apply<'s>(&'s self, opts: &mut PublishOptions<'s>) {
        #[cfg(feature = "publication-options")]
        {
            if let Ok(stated) = &self.stated {
                stated.qos.apply(opts);
                opts.target_peer = stated.destination;
            }
            if let Some(attachment) = &self.attachment {
                opts.set_attachment(attachment.as_slice());
            }
        }
        #[cfg(not(feature = "publication-options"))]
        {
            let _ = (self, opts);
        }
    }

    /// Whether the write states anything it is sent with, so a publisher's write builds its
    /// options rather than going the plain way its filter keeps.
    pub(crate) fn states_anything(&self) -> bool {
        #[cfg(feature = "publication-options")]
        {
            self.attachment.is_some()
                || self
                    .stated
                    .as_ref()
                    .is_ok_and(|stated| stated.qos.any() || stated.destination.is_some())
        }
        #[cfg(not(feature = "publication-options"))]
        {
            let _ = self;
            false
        }
    }

    /// The node the write goes to alone; `None` for every node.
    #[cfg(feature = "publication-options")]
    pub(crate) fn destination(&self) -> Option<&[u8]> {
        self.stated
            .as_ref()
            .ok()
            .and_then(|stated| stated.destination.as_ref())
            .map(SessionZid::as_slice)
    }

    /// The write was addressed to a node no established link reached, and nothing was sent.
    #[cfg(feature = "publication-options")]
    pub(crate) fn no_route(&self) {
        self.outcome.set(Some(ZEXT_SEND_NO_ROUTE));
    }

    /// The write's filter held it back.
    pub(crate) fn held_back(&self) {
        #[cfg(feature = "publication-options")]
        self.outcome.set(Some(ZEXT_SEND_HELD_BACK));
        #[cfg(not(feature = "publication-options"))]
        let _ = self;
    }

    /// The engine answered `sent` of the write.
    pub(crate) fn sent(&self, sent: &Result<usize, wz_capi_port::FanoutError>) {
        #[cfg(feature = "publication-options")]
        self.outcome.set(Some(match sent {
            Ok(_) => ZEXT_SEND_SENT,
            Err(FanoutError::HeldConduit) => ZEXT_SEND_DROPPED,
            Err(_) => ZEXT_SEND_REFUSED,
        }));
        #[cfg(not(feature = "publication-options"))]
        let _ = (self, sent);
    }

    /// Write the report, where the program gave one, and hand back `code`, what the door answers:
    /// what the body found of the write, or for a write it answered before the engine took it,
    /// sent where `code` is `Z_OK` and refused where it is not.
    #[cfg(feature = "publication-options")]
    pub(crate) fn finish(&self, code: ZResult) -> ZResult {
        if let Some(report) = &self.report {
            let outcome = self.outcome.get().unwrap_or(if code == Z_OK {
                ZEXT_SEND_SENT
            } else {
                ZEXT_SEND_REFUSED
            });
            report.put(&zext_send_report_t {
                struct_size: 0,
                outcome,
                reserved: [0; 7],
            });
        }
        code
    }
}

/// Fill in the default publication options, nothing stated, no further than the program's
/// `struct_size` (`crate::sized_options::write_default`).
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(feature = "publication-options")]
#[no_mangle]
pub unsafe extern "C" fn zext_publication_options_default(
    options: *mut zext_publication_options_t,
) {
    // SAFETY: the caller's.
    unsafe { crate::sized_options::write_default(options, &zext_publication_options_t::default()) };
}

/// `z_put` with `publication` stated beside its options (section 1 of the design note): its QoS
/// over the options' for this write, its attachment where the options carry none (`Z_EINVAL` for
/// both, both spent), the one node it goes to, and the report written before the door returns.
/// NULL `publication` is `z_put`.
///
/// # Safety
/// As `z_put`'s; `publication` null or as `WriteStatements::read` requires.
#[cfg(feature = "publication-options")]
#[no_mangle]
pub unsafe extern "C" fn zext_put(
    zs: *const crate::session::z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    payload: *mut z_moved_bytes_t,
    options: *const crate::pubsub::z_put_options_t,
    publication: *const zext_publication_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let stated = unsafe { WriteStatements::read(publication) };
        // SAFETY: the caller's.
        stated.finish(unsafe { crate::pubsub::put_stated(zs, keyexpr, payload, options, &stated) })
    })
}

/// `z_delete` with `publication` stated beside its options, an attachment among them, which the
/// wire's Del carries and zenoh-pico's options have no member for. NULL `publication` is
/// `z_delete`.
///
/// # Safety
/// As `z_delete`'s; `publication` null or as `WriteStatements::read` requires.
#[cfg(feature = "publication-options")]
#[no_mangle]
pub unsafe extern "C" fn zext_delete(
    zs: *const crate::session::z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    options: *const crate::pubsub::z_delete_options_t,
    publication: *const zext_publication_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let stated = unsafe { WriteStatements::read(publication) };
        // SAFETY: the caller's.
        stated.finish(unsafe { crate::pubsub::delete_stated(zs, keyexpr, options, &stated) })
    })
}

/// `z_publisher_put` with `publication` stated beside its options: its QoS over the publisher's
/// for this write alone, the publisher keeping its own, and `ZEXT_SEND_HELD_BACK` reported for a
/// write the publisher's filter held back. A destination is `ZEXT_ERR_UNSUPPORTED` (the module
/// doc). NULL `publication` is `z_publisher_put`.
///
/// # Safety
/// As `z_publisher_put`'s; `publication` null or as `WriteStatements::read` requires.
#[cfg(feature = "publication-options")]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_put(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    payload: *mut z_moved_bytes_t,
    options: *const crate::pubsub::z_publisher_put_options_t,
    publication: *const zext_publication_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let stated = unsafe { WriteStatements::read(publication) };
        // SAFETY: the caller's.
        stated.finish(unsafe {
            crate::pubsub::publisher_put_stated(publisher, payload, options, &stated)
        })
    })
}

/// `z_publisher_delete` with `publication` stated beside its options, an attachment among them.
/// NULL `publication` is `z_publisher_delete`.
///
/// # Safety
/// As `z_publisher_delete`'s; `publication` null or as `WriteStatements::read` requires.
#[cfg(feature = "publication-options")]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_delete(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    options: *const crate::pubsub::z_publisher_delete_options_t,
    publication: *const zext_publication_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let stated = unsafe { WriteStatements::read(publication) };
        // SAFETY: the caller's.
        stated
            .finish(unsafe { crate::pubsub::publisher_delete_stated(publisher, options, &stated) })
    })
}

/// The one node a publisher is declared for, as a door hands it to the declaration body it shares
/// with `z_declare_publisher`: what `zext_declare_publisher` stated and the session's
/// `targeted-publication` policy admitted, or the code its refusal answers, which the body answers
/// once it has consumed what the call moved in. Every other door hands [`DoorNode::NONE`]; a build
/// without `publication-options` keeps no byte of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DoorNode {
    #[cfg(feature = "publication-options")]
    stated: Result<Option<SessionZid>, ZResult>,
}

impl DoorNode {
    /// No node: what every upstream door hands, a publisher for every node.
    pub(crate) const NONE: Self = Self {
        #[cfg(feature = "publication-options")]
        stated: Ok(None),
    };

    /// What `zext_declare_publisher` admitted, or the code it was refused with.
    #[cfg(feature = "publication-options")]
    const fn of(stated: Result<Option<SessionZid>, ZResult>) -> Self {
        Self { stated }
    }

    /// The node the publisher is declared for, or the code the door answers, before anything is
    /// declared: none in a build without `publication-options`, whose doors state none.
    pub(crate) const fn admitted(
        self,
    ) -> Result<Option<wz_session_core::session_zid::SessionZid>, ZResult> {
        #[cfg(feature = "publication-options")]
        {
            self.stated
        }
        #[cfg(not(feature = "publication-options"))]
        {
            let _ = self;
            Ok(None)
        }
    }
}

/// What a publisher's declaration states beside its upstream options, read from a struct the
/// program sized (`crate::sized_in`), each member's zero its absent value: properties of the
/// publisher fixed for its life, which no change of its settings moves.
#[cfg(feature = "publication-options")]
#[repr(C)]
pub struct zext_publisher_declare_options_t {
    /// The bytes of the struct the program was compiled with.
    pub struct_size: usize,
    /// The one node every write of the publisher goes to, BORROWED for the call; null for every
    /// node.
    pub destination: *const z_id_t,
}

#[cfg(feature = "publication-options")]
impl Default for zext_publisher_declare_options_t {
    /// Nothing stated, in a struct of this build's size.
    fn default() -> Self {
        Self {
            struct_size: core::mem::size_of::<Self>(),
            destination: core::ptr::null(),
        }
    }
}

// SAFETY: `#[repr(C)]`, `struct_size` first, and all-zero bytes are its absent values: a null
// destination.
#[cfg(feature = "publication-options")]
unsafe impl crate::sized_in::SizedIn for zext_publisher_declare_options_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The node `declaration` states, admitted by `policy`, the snapshot of the session the
/// publisher is declared on: `None` for no destination, whatever the policy; `Z_ERR_INVALID` for
/// an all-zero id, which names no node; `ZEXT_ERR_POLICY_OFF` while `targeted-publication` is off.
///
/// # Safety
/// `declaration.destination` is null or a readable id.
#[cfg(feature = "publication-options")]
unsafe fn declared_node(
    declaration: &zext_publisher_declare_options_t,
    policy: &SessionPolicy,
) -> Result<Option<SessionZid>, ZResult> {
    // SAFETY: the caller's.
    let Some(id) = (unsafe { declaration.destination.as_ref() }) else {
        return Ok(None);
    };
    let node = node_of(id)?;
    wz_session_core::peer_target::admit_publication_by(Some(node.as_slice()), policy)
        .map_err(target_refusal)?;
    Ok(Some(node))
}

/// What `declaration` states, read under the sized-struct rule and admitted on the session `zs`
/// names, as the door hands it to the declaration body: no node for a null `declaration`;
/// `Z_ERR_NULL` for a struct stating a node on no session.
///
/// # Safety
/// `zs` is null or a live loaned session, and `declaration` null or as
/// [`zext_declare_publisher`] requires.
#[cfg(feature = "publication-options")]
unsafe fn admitted_on(
    zs: *const crate::session::z_loaned_session_t,
    declaration: *const zext_publisher_declare_options_t,
) -> DoorNode {
    if declaration.is_null() {
        return DoorNode::NONE;
    }
    // SAFETY: the caller's.
    DoorNode::of(
        unsafe { crate::sized_in::read_in(declaration) }.and_then(|declaration| {
            if declaration.destination.is_null() {
                return Ok(None);
            }
            // SAFETY: the caller's.
            let Some(handle) = (unsafe { crate::session::session_handle(zs) }) else {
                return Err(Z_ERR_NULL);
            };
            // SAFETY: the caller's: the destination is a readable id.
            unsafe { declared_node(&declaration, &handle.ext.policy) }
        }),
    )
}

/// Fill in the default publisher declaration options, nothing stated, no further than the
/// program's `struct_size` (`crate::sized_options::write_default`).
///
/// # Safety
/// `options` is null or holds `struct_size` writable bytes.
#[cfg(feature = "publication-options")]
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_declare_options_default(
    options: *mut zext_publisher_declare_options_t,
) {
    // SAFETY: the caller's.
    unsafe {
        crate::sized_options::write_default(options, &zext_publisher_declare_options_t::default());
    };
}

/// `z_declare_publisher` with `declaration` stated beside its options: a destination makes every
/// put and delete of the publisher go to that node's link alone, to no group and to none of the
/// session's own subscribers, and its write filter and matching listeners count that node's
/// subscribers alone; its locality is then `Z_LOCALITY_REMOTE` (`Z_EINVAL` for options declaring
/// it for the session's own subscribers alone). Admitted by the session's `targeted-publication`
/// policy (`ZEXT_ERR_POLICY_OFF` while it is off); an engine that cannot address a publisher
/// refuses it with `ZEXT_ERR_UNSUPPORTED`. NULL `declaration` is `z_declare_publisher`. The
/// options' moved encoding is consumed on every path once `publisher` is a valid out-parameter,
/// and a refused declaration leaves `publisher` null.
///
/// # Safety
/// As `z_declare_publisher`'s; `declaration` null or a struct of `struct_size` readable bytes
/// whose destination is null or a readable id.
#[cfg(feature = "publication-options")]
#[no_mangle]
pub unsafe extern "C" fn zext_declare_publisher(
    zs: *const crate::session::z_loaned_session_t,
    publisher: *mut crate::pubsub::z_owned_publisher_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    options: *const crate::pubsub::z_publisher_options_t,
    declaration: *const zext_publisher_declare_options_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        let node = unsafe { admitted_on(zs, declaration) };
        // SAFETY: the caller's.
        unsafe { crate::pubsub::declare_publisher_addressed(zs, publisher, keyexpr, options, node) }
    })
}

#[cfg(test)]
mod door_node {
    use super::*;

    /// An upstream door states no node. Turned red by a `NONE` that holds a node or a refusal.
    #[test]
    fn an_upstream_door_states_no_node() {
        assert_eq!(DoorNode::NONE.admitted(), Ok(None));
    }

    /// A door's admitted node and its refusal are handed on as they were made. Turned red by an
    /// `of` that drops either.
    #[cfg(feature = "publication-options")]
    #[test]
    fn a_doors_node_and_its_refusal_are_handed_on() {
        let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        assert_eq!(DoorNode::of(Ok(Some(node))).admitted(), Ok(Some(node)));
        assert_eq!(
            DoorNode::of(Err(ZEXT_ERR_POLICY_OFF)).admitted(),
            Err(ZEXT_ERR_POLICY_OFF)
        );
    }
}

#[cfg(all(test, feature = "publication-options"))]
mod tests {
    use super::*;
    use wz_session_core::policy::{TargetedPublication, TargetedQuery};

    /// Options of this build's size with `qos_stated` and the members set as given.
    fn stating(
        qos_stated: u32,
        congestion: u8,
        priority: u8,
        reliability: u8,
    ) -> zext_publication_options_t {
        zext_publication_options_t {
            qos_stated,
            congestion_control: congestion,
            priority,
            reliability,
            ..zext_publication_options_t::default()
        }
    }

    /// What reading `options` answers once admitted on a session of `policy`.
    fn answer(options: &zext_publication_options_t, policy: Option<&SessionPolicy>) -> ZResult {
        // SAFETY: a live struct of its size, holding no pointer but those the caller set.
        let stated = unsafe { WriteStatements::read(options) };
        stated
            .admitted(None, policy)
            .map_or_else(|code| code, |()| Z_OK)
    }

    /// The options are read under the sized-struct rule: a struct of the base or this build's
    /// size is taken, a short one is `Z_EINVAL`, a longer one is taken when its tail is zero and
    /// `ZEXT_ERR_UNSUPPORTED` when it is not. Turned red by a reading that skips `read_in`.
    #[test]
    fn the_options_are_read_under_the_size_rule() {
        let policy = SessionPolicy::defaults();
        crate::sized_in::the_size_rule_holds(&zext_publication_options_t::default(), Z_OK, |at| {
            // SAFETY: the rule's buffers hold their `struct_size` bytes, every pointer null.
            let stated = unsafe { WriteStatements::read(at) };
            stated
                .admitted(None, Some(&policy))
                .map_or_else(|code| code, |()| Z_OK)
        });
        // SAFETY: a null struct is the case under test.
        let none = unsafe { WriteStatements::read(core::ptr::null()) };
        assert_eq!(
            none.admitted(None, None),
            Ok(()),
            "NULL is the upstream twin"
        );
        assert!(!none.states_anything());
    }

    /// The default door writes nothing stated and keeps the program's size and its bytes past
    /// this build's struct. Turned red by a default that states a member.
    #[test]
    fn the_default_states_nothing() {
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &zext_publication_options_t::default(),
            |a, b| {
                (
                    a.struct_size,
                    a.qos_stated,
                    a.congestion_control,
                    a.priority,
                ) == (
                    b.struct_size,
                    b.qos_stated,
                    b.congestion_control,
                    b.priority,
                ) && (a.reliability, a.is_express) == (b.reliability, b.is_express)
                    && a.attachment == b.attachment
                    && a.destination == b.destination
                    && a.report == b.report
            },
            |at| {
                // SAFETY: the check's buffers hold their `struct_size` bytes.
                unsafe { zext_publication_options_default(at) }
            },
        );
    }

    /// A bit of `qos_stated` this library has no member for is `ZEXT_ERR_UNSUPPORTED`, and a
    /// stated value zenoh-pico's enum does not name `Z_EINVAL`; a member not stated is not read,
    /// whatever it holds. Turned red by a reader that takes an unknown bit or clamps a value.
    #[test]
    fn a_qos_member_is_refused_by_what_it_states() {
        let policy = Some(SessionPolicy::defaults());
        let policy = policy.as_ref();
        assert_eq!(
            answer(&stating(1 << 4, 0, 0, 0), policy),
            ZEXT_ERR_UNSUPPORTED
        );
        assert_eq!(
            answer(&stating(ZEXT_QOS_CONGESTION_CONTROL, 2, 0, 0), policy),
            Z_EINVAL
        );
        for priority in [0, 8] {
            assert_eq!(
                answer(&stating(ZEXT_QOS_PRIORITY, 0, priority, 0), policy),
                Z_EINVAL
            );
        }
        assert_eq!(
            answer(&stating(ZEXT_QOS_RELIABILITY, 0, 0, 2), policy),
            Z_EINVAL
        );
        assert_eq!(
            answer(&stating(0, 9, 9, 9), policy),
            Z_OK,
            "nothing stated, nothing read"
        );
        assert_eq!(
            answer(&stating(QOS_KNOWN, 1, 7, 1), policy),
            Z_OK,
            "every member at a value its enum names"
        );
    }

    /// The stated members are laid over the write's own, and the others are left as they were.
    /// Turned red by an overlay that writes a member not stated, or misses one that is.
    #[test]
    fn the_stated_qos_is_laid_over_the_writes_own() {
        let options = zext_publication_options_t {
            is_express: 1,
            ..stating(
                ZEXT_QOS_PRIORITY | ZEXT_QOS_EXPRESS | ZEXT_QOS_RELIABILITY,
                0,
                2,
                1,
            )
        };
        // SAFETY: a live struct of its size, every pointer null.
        let stated = unsafe { WriteStatements::read(&options) };
        assert!(stated.states_anything());
        let mut opts = PublishOptions::default();
        opts.set_congestion_control(CongestionControl::Block);
        opts.set_priority(Priority::from_wire(6));
        opts.reliability = Reliability::Reliable;
        stated.apply(&mut opts);
        let qos = opts.qos.expect("a QoS is stated");
        assert_eq!(qos.priority(), Priority::from_wire(2));
        assert!(qos.is_express());
        assert_eq!(
            qos.congestion(),
            CongestionControl::Block,
            "a member not stated keeps the write's own"
        );
        assert_eq!(opts.reliability, Reliability::BestEffort);
        assert_eq!(opts.target_peer, None);
    }

    /// A destination names a node by its id without the trailing zero bytes; an all-zero id is
    /// `Z_ERR_INVALID`; the session's `targeted-publication` policy admits it
    /// (`ZEXT_ERR_POLICY_OFF` while it is off, `targeted-query` on or not) and a publisher's
    /// write, which reads no session's policy, is refused it. Turned red by a destination admitted
    /// while the policy is off, one admitted by the query's policy, or one a publisher sends.
    #[test]
    fn a_destination_is_admitted_by_the_sessions_policy_alone() {
        let node = z_id_t {
            id: [0xc7, 0xd1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let options = zext_publication_options_t {
            destination: &node,
            ..zext_publication_options_t::default()
        };
        let off = SessionPolicy::defaults();
        assert!(!off.targeted_publication(), "the policy is off by default");
        assert_eq!(answer(&options, Some(&off)), ZEXT_ERR_POLICY_OFF);
        assert_eq!(
            answer(&options, None),
            ZEXT_ERR_UNSUPPORTED,
            "a publisher's write"
        );
        let mut queries = SessionPolicy::defaults();
        if queries.select_targeted_query(TargetedQuery::On).is_ok() {
            assert_eq!(
                answer(&options, Some(&queries)),
                ZEXT_ERR_POLICY_OFF,
                "the query's policy admits no write"
            );
        }
        let mut on = SessionPolicy::defaults();
        if on
            .select_targeted_publication(TargetedPublication::On)
            .is_ok()
        {
            assert_eq!(answer(&options, Some(&on)), Z_OK);
        }
        // SAFETY: a live struct of its size whose destination is a live id.
        let stated = unsafe { WriteStatements::read(&options) };
        assert_eq!(stated.destination(), Some(&[0xc7, 0xd1][..]));
        let mut opts = PublishOptions::default();
        stated.apply(&mut opts);
        assert_eq!(
            opts.target_peer(),
            Some(&[0xc7, 0xd1][..]),
            "the write carries it"
        );

        let nobody = z_id_t { id: [0; 16] };
        let options = zext_publication_options_t {
            destination: &nobody,
            ..zext_publication_options_t::default()
        };
        assert_eq!(answer(&options, Some(&on)), Z_ERR_INVALID);
    }

    /// The attachment is spent whenever the struct is read, a refused one included, and laid on
    /// the write; one stated beside an attachment the upstream options carry is `Z_EINVAL`. A
    /// struct short of its base is not read, and its attachment stays the program's. Turned red by
    /// an attachment a refusal leaves unspent, or two taken for one write.
    #[test]
    fn the_attachment_is_spent_whenever_the_struct_is_read() {
        let owned = || {
            // SAFETY: an owned slot of zero bytes is the null one.
            let mut bytes: crate::abi::z_owned_bytes_t = unsafe { core::mem::zeroed() };
            // SAFETY: a fresh owned slot and a NUL-terminated text.
            let code = unsafe { crate::bytes::z_bytes_copy_from_str(&mut bytes, c"att".as_ptr()) };
            assert_eq!(code, Z_OK);
            bytes
        };
        let mut refused = owned();
        let options = zext_publication_options_t {
            // SAFETY: the owned bytes live through the read.
            attachment: unsafe { crate::bytes::z_bytes_move(&mut refused) },
            ..stating(1 << 4, 0, 0, 0)
        };
        assert_eq!(answer(&options, None), ZEXT_ERR_UNSUPPORTED);
        assert!(
            refused.handle.is_null(),
            "a refused write spent its attachment"
        );

        let mut kept = owned();
        let options = zext_publication_options_t {
            // SAFETY: as above.
            attachment: unsafe { crate::bytes::z_bytes_move(&mut kept) },
            ..zext_publication_options_t::default()
        };
        // SAFETY: a live struct of its size whose attachment is a live moved payload.
        let stated = unsafe { WriteStatements::read(&options) };
        assert!(kept.handle.is_null(), "taken as the struct is read");
        assert!(stated.states_anything());
        let mut opts = PublishOptions::default();
        assert_eq!(stated.admitted(Some(&opts), None), Ok(()));
        stated.apply(&mut opts);
        assert_eq!(opts.attachment, Some(&b"att"[..]));
        let mut carried = PublishOptions::default();
        carried.set_attachment(b"own");
        assert_eq!(
            stated.admitted(Some(&carried), None),
            Err(Z_EINVAL),
            "two attachments for one write"
        );

        let mut short = owned();
        let options = zext_publication_options_t {
            struct_size: core::mem::size_of::<usize>(),
            // SAFETY: as above.
            attachment: unsafe { crate::bytes::z_bytes_move(&mut short) },
            ..zext_publication_options_t::default()
        };
        assert_eq!(answer(&options, None), Z_EINVAL);
        assert!(
            !short.handle.is_null(),
            "a struct not read leaves its attachment"
        );
        // SAFETY: the program's own bytes, let go once.
        unsafe { crate::bytes::z_bytes_drop(crate::bytes::z_bytes_move(&mut short)) };
    }

    /// The report is written last with what the body found of the write, or, for a write answered
    /// before the engine took it, sent for `Z_OK` and refused for any other code; a short report
    /// refuses the write with `Z_EINVAL` and is left as it was. Turned red by a report left
    /// unwritten on a refusal, or one written short of its size.
    #[test]
    fn the_report_says_what_became_of_the_write() {
        let fresh = || zext_send_report_t {
            struct_size: core::mem::size_of::<zext_send_report_t>(),
            outcome: 0xA5,
            reserved: [0xA5; 7],
        };
        let read = |report: &mut zext_send_report_t| {
            let options = zext_publication_options_t {
                report,
                ..zext_publication_options_t::default()
            };
            // SAFETY: a live struct of its size whose report is a live struct of its size.
            unsafe { WriteStatements::read(&options) }
        };
        // What the write does, what its door answers, and what the report then says.
        type Case<'a> = (&'a dyn Fn(&WriteStatements), ZResult, zext_send_outcome_t);
        let cases: [Case<'_>; 6] = [
            (&|_| {}, Z_OK, ZEXT_SEND_SENT),
            (&|_| {}, Z_ERR_NULL, ZEXT_SEND_REFUSED),
            (&|stated| stated.held_back(), Z_OK, ZEXT_SEND_HELD_BACK),
            (&|stated| stated.no_route(), Z_OK, ZEXT_SEND_NO_ROUTE),
            (
                &|stated| stated.sent(&Err(FanoutError::HeldConduit)),
                Z_OK,
                ZEXT_SEND_DROPPED,
            ),
            (&|stated| stated.sent(&Ok(0)), Z_OK, ZEXT_SEND_SENT),
        ];
        for (body, code, outcome) in cases {
            let mut report = fresh();
            let stated = read(&mut report);
            body(&stated);
            assert_eq!(stated.finish(code), code, "the code is handed back");
            drop(stated);
            assert_eq!(
                report,
                zext_send_report_t {
                    struct_size: core::mem::size_of::<zext_send_report_t>(),
                    outcome,
                    reserved: [0; 7],
                }
            );
        }
        crate::sized::a_short_struct_is_refused_untouched::<zext_send_report_t, _>(
            |at| {
                let options = zext_publication_options_t {
                    report: at,
                    ..zext_publication_options_t::default()
                };
                // SAFETY: a live struct of its size; the report is the check's buffer.
                let stated = unsafe { WriteStatements::read(&options) };
                stated.finish(
                    stated
                        .admitted(None, None)
                        .map_or_else(|code| code, |()| Z_OK),
                )
            },
            Z_EINVAL,
        );
    }

    /// Neither struct has padding on the target, so a member a later library adds lies past the
    /// bytes of this one. Turned red by a member whose width leaves a hole.
    #[test]
    fn the_structs_have_no_padding() {
        use core::mem::{offset_of, size_of};
        assert_eq!(
            size_of::<zext_send_report_t>(),
            offset_of!(zext_send_report_t, reserved) + 7
        );
        assert_eq!(offset_of!(zext_send_report_t, outcome), size_of::<usize>());
        let pointers = 3 * size_of::<*const u8>();
        assert_eq!(
            size_of::<zext_publication_options_t>(),
            offset_of!(zext_publication_options_t, attachment) + pointers
        );
        assert_eq!(
            offset_of!(zext_publication_options_t, attachment),
            offset_of!(zext_publication_options_t, is_express) + 1
        );
        assert_eq!(
            offset_of!(zext_publication_options_t, qos_stated),
            size_of::<usize>()
        );
        assert_eq!(
            size_of::<zext_publisher_declare_options_t>(),
            size_of::<usize>() + size_of::<*const u8>()
        );
        assert_eq!(
            offset_of!(zext_publisher_declare_options_t, destination),
            size_of::<usize>()
        );
    }

    /// What reading a publisher's declaration at `at` answers on a session of `policy`.
    fn declared(at: *const zext_publisher_declare_options_t, policy: &SessionPolicy) -> ZResult {
        // SAFETY: the caller's: a struct of its `struct_size` readable bytes whose destination is
        // null or a live id.
        unsafe { crate::sized_in::read_in(at) }
            .and_then(|declaration| {
                // SAFETY: as above.
                unsafe { declared_node(&declaration, policy) }
            })
            .map_or_else(|code| code, |_| Z_OK)
    }

    /// A publisher's declaration options are read under the sized-struct rule, and the default
    /// door writes nothing stated no further than the program's size. Turned red by a reading that
    /// skips `read_in`, or a default that states a destination.
    #[test]
    fn the_declare_options_are_read_under_the_size_rule() {
        let policy = SessionPolicy::defaults();
        crate::sized_in::the_size_rule_holds(
            &zext_publisher_declare_options_t::default(),
            Z_OK,
            |at| declared(at, &policy),
        );
        crate::sized_options::the_default_writes_no_further_than_its_size(
            &zext_publisher_declare_options_t::default(),
            |a, b| a.struct_size == b.struct_size && a.destination == b.destination,
            |at| {
                // SAFETY: the check's buffers hold their `struct_size` bytes.
                unsafe { zext_publisher_declare_options_default(at) }
            },
        );
    }

    /// A publisher's destination is the node its id names, without the trailing zero bytes; an
    /// all-zero id is `Z_ERR_INVALID`; the session's `targeted-publication` policy admits it
    /// (`ZEXT_ERR_POLICY_OFF` while it is off, `targeted-query` on or not), and no destination
    /// is admitted whatever the policy. A null declaration is no node, and a destination stated on
    /// no session is `Z_ERR_NULL`. Turned red by a destination admitted while the policy is off,
    /// one admitted by the query's policy, or a node other than the one the id names.
    #[test]
    fn a_publishers_destination_is_admitted_by_targeted_publication() {
        let node = z_id_t {
            id: [0xc7, 0xd1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let addressed = zext_publisher_declare_options_t {
            destination: &node,
            ..zext_publisher_declare_options_t::default()
        };
        let off = SessionPolicy::defaults();
        assert!(!off.targeted_publication());
        assert_eq!(declared(&addressed, &off), ZEXT_ERR_POLICY_OFF);
        assert_eq!(
            declared(&zext_publisher_declare_options_t::default(), &off),
            Z_OK,
            "no destination needs no policy"
        );
        let mut queries = SessionPolicy::defaults();
        if queries.select_targeted_query(TargetedQuery::On).is_ok() {
            assert_eq!(declared(&addressed, &queries), ZEXT_ERR_POLICY_OFF);
        }
        let mut on = SessionPolicy::defaults();
        if on
            .select_targeted_publication(TargetedPublication::On)
            .is_ok()
        {
            // SAFETY: a live struct whose destination is a live id.
            let admitted = unsafe { declared_node(&addressed, &on) };
            assert_eq!(
                admitted,
                Ok(Some(SessionZid::new(&[0xc7, 0xd1]).expect("a zid")))
            );
            let nobody = z_id_t { id: [0; 16] };
            let nobody = zext_publisher_declare_options_t {
                destination: &nobody,
                ..zext_publisher_declare_options_t::default()
            };
            assert_eq!(declared(&nobody, &on), Z_ERR_INVALID);
        }
        // SAFETY: null pointers are the cases under test; the declaration is a live struct.
        unsafe {
            assert_eq!(
                admitted_on(core::ptr::null(), core::ptr::null()),
                DoorNode::NONE
            );
            assert_eq!(
                admitted_on(core::ptr::null(), &addressed).admitted(),
                Err(Z_ERR_NULL),
                "a destination on no session"
            );
            assert_eq!(
                admitted_on(
                    core::ptr::null(),
                    &zext_publisher_declare_options_t::default()
                )
                .admitted(),
                Ok(None)
            );
        }
    }

    /// The declaring door refuses a null out-parameter. Turned red by a door that writes through
    /// it.
    #[test]
    fn a_publisher_declared_into_nothing_is_refused() {
        // SAFETY: the null out-parameter is the case under test.
        let code = unsafe {
            zext_declare_publisher(
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            )
        };
        assert_eq!(code, Z_ERR_NULL);
    }
}

/// The doors over linked sessions: one that listens and those that dial it, opened from configs
/// that state each one's `targeted-publication`.
#[cfg(all(
    test,
    feature = "publication-options",
    feature = "peer",
    feature = "config-policy",
    feature = "config-limits"
))]
mod sessions {
    use core::ffi::{c_int, c_void, CStr};
    use std::ffi::CString;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::abi::{z_loaned_keyexpr_t, z_owned_bytes_t};
    use crate::config_policy::zext_config_policy;
    use crate::result::{ZEXT_ERR_POLICY_OFF, ZEXT_ERR_UNSUPPORTED, Z_EINVAL};
    use crate::zid::z_info_zid;
    use crate::{
        z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
        z_config_default, z_config_loan_mut, z_config_move, z_declare_publisher,
        z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_closure_sample_t,
        z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_owned_subscriber_t,
        z_publisher_drop, z_publisher_loan, z_publisher_move, z_publisher_put, z_put,
        z_put_options_default, z_put_options_t, z_sample_attachment, z_sample_keyexpr,
        z_sample_kind, z_sample_priority, z_session_drop, z_session_loan, z_session_loan_mut,
        z_session_move, z_subscriber_drop, z_subscriber_move, zp_config_insert,
        Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_SAMPLE_KIND_DELETE, Z_SAMPLE_KIND_PUT,
    };

    /// One sample a subscriber heard: its key, kind, priority and attachment.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Heard {
        key: String,
        kind: crate::z_sample_kind_t,
        priority: c_int,
        attachment: Option<Vec<u8>>,
    }

    unsafe extern "C" fn hear(sample: *const z_loaned_sample_t, context: *mut c_void) {
        let heard = &*context.cast::<Mutex<Vec<Heard>>>();
        let key = crate::keyexpr::keyexpr_str(z_sample_keyexpr(sample)).unwrap_or_default();
        let attachment = crate::bytes::bytes_ref(z_sample_attachment(sample))
            .map(|bytes| bytes.as_slice().to_vec());
        heard.lock().expect("the list").push(Heard {
            key: key.to_owned(),
            kind: z_sample_kind(sample),
            priority: z_sample_priority(sample),
            attachment,
        });
    }

    /// A session opened from a config that names `locator` under `key`, its
    /// `targeted-publication` stated `targeted`, which the test build's domain holds both values
    /// of, with room for a subscriber and two publishers.
    unsafe fn open(key: u8, locator: &str, targeted: &CStr) -> z_owned_session_t {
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
        assert_eq!(
            zext_config_policy(
                z_config_loan_mut(&mut config),
                c"targeted-publication".as_ptr(),
                targeted.as_ptr(),
            ),
            Z_OK,
            "the test build's domain of targeted-publication holds {targeted:?}"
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

    unsafe fn payload() -> z_owned_bytes_t {
        let mut bytes: z_owned_bytes_t = core::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut bytes, c"x".as_ptr()), Z_OK);
        bytes
    }

    fn fresh_report() -> zext_send_report_t {
        zext_send_report_t {
            struct_size: core::mem::size_of::<zext_send_report_t>(),
            outcome: 0xA5,
            reserved: [0xA5; 7],
        }
    }

    /// Wait until `done`, for at most ten seconds.
    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn heard_on(heard: &Mutex<Vec<Heard>>, key: &str) -> Vec<Heard> {
        heard
            .lock()
            .expect("the list")
            .iter()
            .filter(|sample| sample.key == key)
            .cloned()
            .collect()
    }

    /// A session that dialled a listening one writes through the four doors: a delete carries the
    /// attachment its statements gave it, a put and a publisher's put are heard with the priority
    /// stated for them while the next plain write is heard with its own, a put addressed to the
    /// listener reaches it and one addressed to a node no link reaches reports
    /// `ZEXT_SEND_NO_ROUTE` and reaches nobody, a publisher's write is refused a destination, and
    /// a publisher's write its filter holds back, nothing matching it, reports
    /// `ZEXT_SEND_HELD_BACK` where `z_publisher_put` answers `Z_OK` alike.
    /// The CONTROL for the write that reaches nobody is a plain put made after it on the one link,
    /// heard while it is not. Turned red by a door that drops what it states, or sends a write
    /// addressed to no one.
    #[test]
    fn a_write_is_sent_as_its_statements_say() {
        let locator = format!(
            "tcp/127.0.0.1:{}",
            wz_runtime_tokio_test_support::free_port()
        );
        let heard = Mutex::new(Vec::<Heard>::new());
        let ctx = core::ptr::from_ref(&heard).cast_mut().cast::<c_void>();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let listener = open(Z_CONFIG_LISTEN_KEY, &locator, c"off");
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            let all = key("demo/pubopt/**");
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
            let dialler = open(Z_CONFIG_CONNECT_KEY, &locator, c"on");
            let zs = z_session_loan(&dialler);
            let ready = key("demo/pubopt/ready");
            until("the link", || {
                let mut bytes = payload();
                z_put(zs, &ready, z_bytes_move(&mut bytes), core::ptr::null());
                !heard_on(&heard, "demo/pubopt/ready").is_empty()
            });

            // A delete's attachment.
            let mut attachment = payload();
            let mut report = fresh_report();
            let deleted = key("demo/pubopt/deleted");
            let stated = zext_publication_options_t {
                attachment: z_bytes_move(&mut attachment),
                report: &mut report,
                ..zext_publication_options_t::default()
            };
            assert_eq!(zext_delete(zs, &deleted, core::ptr::null(), &stated), Z_OK);
            assert_eq!(report.outcome, ZEXT_SEND_SENT);
            until("the delete", || {
                !heard_on(&heard, "demo/pubopt/deleted").is_empty()
            });
            let delete = &heard_on(&heard, "demo/pubopt/deleted")[0];
            assert_eq!(delete.kind, Z_SAMPLE_KIND_DELETE);
            assert_eq!(delete.attachment.as_deref(), Some(&b"x"[..]));

            // A put's own priority, and the next plain put's.
            let priority = key("demo/pubopt/priority");
            let stated = zext_publication_options_t {
                qos_stated: ZEXT_QOS_PRIORITY,
                priority: 2,
                ..zext_publication_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    zs,
                    &priority,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_OK
            );
            let mut bytes = payload();
            assert_eq!(
                z_put(zs, &priority, z_bytes_move(&mut bytes), core::ptr::null()),
                Z_OK
            );
            until("both puts", || {
                heard_on(&heard, "demo/pubopt/priority").len() == 2
            });
            let both: Vec<c_int> = heard_on(&heard, "demo/pubopt/priority")
                .iter()
                .map(|sample| sample.priority)
                .collect();
            assert_eq!(both, [2, 5], "the stated priority, then the put's own");
            assert!(heard_on(&heard, "demo/pubopt/priority")
                .iter()
                .all(|sample| sample.kind == Z_SAMPLE_KIND_PUT));

            // A publisher's write with a priority of its own, then its declared one.
            let published = key("demo/pubopt/publisher");
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(zs, &mut publisher, &published, core::ptr::null()),
                Z_OK
            );
            let stated = zext_publication_options_t {
                qos_stated: ZEXT_QOS_PRIORITY,
                priority: 3,
                ..zext_publication_options_t::default()
            };
            until("the publisher's stated put", || {
                let mut bytes = payload();
                let code = zext_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated,
                );
                assert_eq!(code, Z_OK);
                !heard_on(&heard, "demo/pubopt/publisher").is_empty()
            });
            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null()
                ),
                Z_OK
            );
            until("the publisher's plain put", || {
                heard_on(&heard, "demo/pubopt/publisher")
                    .iter()
                    .any(|sample| sample.priority == 5)
            });
            assert!(heard_on(&heard, "demo/pubopt/publisher")
                .iter()
                .all(|sample| sample.priority == 3 || sample.priority == 5));
            assert_eq!(heard_on(&heard, "demo/pubopt/publisher")[0].priority, 3);
            let listener_id = z_info_zid(z_session_loan(&listener));
            let mut report = fresh_report();
            let stated = zext_publication_options_t {
                destination: &listener_id,
                report: &mut report,
                ..zext_publication_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                ZEXT_ERR_UNSUPPORTED,
                "a publisher's write names no node"
            );
            assert_eq!(report.outcome, ZEXT_SEND_REFUSED);
            assert!(bytes.handle.is_null(), "its payload spent");
            z_publisher_drop(z_publisher_move(&mut publisher));

            // A publisher nothing matches: its write is held back, which only the report tells.
            let lonely = key("demo/held/lonely");
            let mut publisher: z_owned_publisher_t = core::mem::zeroed();
            assert_eq!(
                z_declare_publisher(zs, &mut publisher, &lonely, core::ptr::null()),
                Z_OK
            );
            let mut bytes = payload();
            assert_eq!(
                z_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null()
                ),
                Z_OK,
                "the upstream twin answers Z_OK"
            );
            let mut report = fresh_report();
            let stated = zext_publication_options_t {
                report: &mut report,
                ..zext_publication_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_publisher_put(
                    z_publisher_loan(&publisher),
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_OK
            );
            assert_eq!(report.outcome, ZEXT_SEND_HELD_BACK);
            z_publisher_drop(z_publisher_move(&mut publisher));

            // A put addressed to the listener, and one addressed to nobody.
            let addressed = key("demo/pubopt/addressed");
            let mut report = fresh_report();
            let stated = zext_publication_options_t {
                destination: &listener_id,
                report: &mut report,
                ..zext_publication_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    zs,
                    &addressed,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_OK
            );
            assert_eq!(report.outcome, ZEXT_SEND_SENT);
            until("the addressed put", || {
                !heard_on(&heard, "demo/pubopt/addressed").is_empty()
            });
            let nobody = crate::zid::z_id_t { id: [0xee; 16] };
            let nowhere = key("demo/pubopt/nowhere");
            let mut report = fresh_report();
            let stated = zext_publication_options_t {
                destination: &nobody,
                report: &mut report,
                ..zext_publication_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    zs,
                    &nowhere,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_OK
            );
            assert_eq!(report.outcome, ZEXT_SEND_NO_ROUTE);
            assert!(bytes.handle.is_null(), "its payload spent");
            let after = key("demo/pubopt/after");
            let mut bytes = payload();
            assert_eq!(
                z_put(zs, &after, z_bytes_move(&mut bytes), core::ptr::null()),
                Z_OK
            );
            until("the CONTROL", || {
                !heard_on(&heard, "demo/pubopt/after").is_empty()
            });
            assert!(
                heard_on(&heard, "demo/pubopt/nowhere").is_empty(),
                "a write addressed to no linked node reached nobody"
            );

            // The listener's policy is off: it addresses no write, and spends what it was handed.
            let dialler_id = z_info_zid(zs);
            let mut report = fresh_report();
            let stated = zext_publication_options_t {
                destination: &dialler_id,
                report: &mut report,
                ..zext_publication_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    z_session_loan(&listener),
                    &after,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                ZEXT_ERR_POLICY_OFF
            );
            assert_eq!(report.outcome, ZEXT_SEND_REFUSED);
            assert!(bytes.handle.is_null(), "its payload spent");

            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            close(dialler);
            close(listener);
        }
    }

    /// A put that carries an attachment in its options and in its statements is `Z_EINVAL`, both
    /// spent and nothing sent; a short report refuses the write and is left as it was. Turned red by
    /// a door that sends a write with two attachments, or writes a report short of its size.
    #[test]
    fn a_write_refused_spends_what_it_moved_in() {
        let locator = format!(
            "tcp/127.0.0.1:{}",
            wz_runtime_tokio_test_support::free_port()
        );
        // SAFETY: as above.
        unsafe {
            let session = open(Z_CONFIG_LISTEN_KEY, &locator, c"off");
            let zs = z_session_loan(&session);
            let lonely = key("demo/pubopt/lonely");
            let mut options: z_put_options_t = core::mem::zeroed();
            z_put_options_default(&mut options);
            let mut own = payload();
            options.attachment = z_bytes_move(&mut own);
            let mut extra = payload();
            let mut report = fresh_report();
            let stated = zext_publication_options_t {
                attachment: z_bytes_move(&mut extra),
                report: &mut report,
                ..zext_publication_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(zs, &lonely, z_bytes_move(&mut bytes), &options, &stated),
                Z_EINVAL
            );
            assert_eq!(report.outcome, ZEXT_SEND_REFUSED);
            assert!(own.handle.is_null() && extra.handle.is_null() && bytes.handle.is_null());

            let mut short = zext_send_report_t {
                struct_size: 1,
                ..fresh_report()
            };
            let stated = zext_publication_options_t {
                report: &mut short,
                ..zext_publication_options_t::default()
            };
            let mut bytes = payload();
            assert_eq!(
                zext_put(
                    zs,
                    &lonely,
                    z_bytes_move(&mut bytes),
                    core::ptr::null(),
                    &stated
                ),
                Z_EINVAL
            );
            assert_eq!(
                (short.struct_size, short.outcome),
                (1, 0xA5),
                "left as it was"
            );
            assert!(bytes.handle.is_null(), "its payload spent");
            close(session);
        }
    }

    /// A subscriber on `keyexpr` of `zs` that pushes what it hears into `heard`.
    unsafe fn subscribe(
        zs: *const crate::z_loaned_session_t,
        keyexpr: &'static str,
        heard: &Mutex<Vec<Heard>>,
    ) -> z_owned_subscriber_t {
        let ctx = core::ptr::from_ref(heard).cast_mut().cast::<c_void>();
        let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
        assert_eq!(z_closure_sample(&mut closure, Some(hear), None, ctx), Z_OK);
        let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
        assert_eq!(
            z_declare_subscriber(
                zs,
                &mut subscriber,
                &key(keyexpr),
                z_closure_sample_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        subscriber
    }

    /// A publisher of `zs` on `keyexpr` declared for the node `node` names (none for null),
    /// and what the door answered.
    unsafe fn declare_for(
        zs: *const crate::z_loaned_session_t,
        keyexpr: &'static str,
        node: *const crate::zid::z_id_t,
    ) -> (z_owned_publisher_t, ZResult) {
        let declaration = zext_publisher_declare_options_t {
            destination: node,
            ..zext_publisher_declare_options_t::default()
        };
        let mut publisher: z_owned_publisher_t = core::mem::zeroed();
        let code = zext_declare_publisher(
            zs,
            &mut publisher,
            &key(keyexpr),
            core::ptr::null(),
            &declaration,
        );
        (publisher, code)
    }

    /// The matching status of `publisher`.
    unsafe fn matching(publisher: &z_owned_publisher_t) -> bool {
        let mut status = crate::matching::z_matching_status_t { matching: false };
        assert_eq!(
            crate::matching::z_publisher_get_matching_status(
                z_publisher_loan(publisher),
                &mut status
            ),
            Z_OK
        );
        status.matching
    }

    /// Whether every byte of `block` is zero: an owned block a refused declaration left null.
    fn is_null<T>(block: &T) -> bool {
        // SAFETY: `block` is a live value of `size_of::<T>()` bytes, read as bytes.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                core::ptr::from_ref(block).cast::<u8>(),
                core::mem::size_of::<T>(),
            )
        };
        bytes.iter().all(|byte| *byte == 0)
    }

    /// A session two nodes dialled declares a publisher for one of them: every put of it reaches
    /// that node and not the other, which hears a plain put made after it on its own link (the
    /// CONTROL); its matching status counts that node's subscribers alone, so a publisher for it
    /// on a key only the other node subscribes to matches nothing and its put is held back, while
    /// a plain publisher on that key matches (the CONTROL). A write of it that names a node of its
    /// own is refused, and so is a change of its locality, which reads back as remote. A session
    /// whose `targeted-publication` is off declares no such publisher, nor does an engine that
    /// cannot address one. Turned red by a declaration whose node does not reach the write filter
    /// (`FilteredRequest::node`), a put that does not read it (`Reach::of_row`), or a matching
    /// status that counts every face (`declares_at`).
    #[test]
    fn a_publisher_declared_for_one_node_writes_to_it_alone() {
        let locator = format!(
            "tcp/127.0.0.1:{}",
            wz_runtime_tokio_test_support::free_port()
        );
        let (to_x, to_y) = (
            Mutex::new(Vec::<Heard>::new()),
            Mutex::new(Vec::<Heard>::new()),
        );
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go before the frame ends.
        unsafe {
            let hub = open(Z_CONFIG_LISTEN_KEY, &locator, c"on");
            let x = open(Z_CONFIG_CONNECT_KEY, &locator, c"off");
            let y = open(Z_CONFIG_CONNECT_KEY, &locator, c"off");
            let mut subscribers = [
                subscribe(z_session_loan(&x), "demo/addr/both/**", &to_x),
                subscribe(z_session_loan(&y), "demo/addr/both/**", &to_y),
                subscribe(z_session_loan(&y), "demo/addr/y/**", &to_y),
            ];
            let zs = z_session_loan(&hub);
            let ready = key("demo/addr/both/ready");
            until("both links", || {
                let mut bytes = payload();
                z_put(zs, &ready, z_bytes_move(&mut bytes), core::ptr::null());
                !heard_on(&to_x, "demo/addr/both/ready").is_empty()
                    && !heard_on(&to_y, "demo/addr/both/ready").is_empty()
            });
            let x_id = z_info_zid(z_session_loan(&x));
            let hub_id = z_info_zid(zs);

            // A session whose policy is off declares none, and leaves the block null.
            let (refused, code) = declare_for(z_session_loan(&x), "demo/addr/both/off", &hub_id);
            assert_eq!(code, ZEXT_ERR_POLICY_OFF);
            assert!(is_null(&refused), "a refused publisher is left null");

            let (mut publisher, code) = declare_for(zs, "demo/addr/both/one", &x_id);
            if cfg!(feature = "engine-tokio") {
                assert_eq!(
                    code, ZEXT_ERR_UNSUPPORTED,
                    "the tokio engine addresses none"
                );
                assert!(is_null(&publisher));
            } else {
                assert_eq!(code, Z_OK);
                until("the publisher to match", || matching(&publisher));

                // A write of it naming a node of its own is refused.
                let mut report = fresh_report();
                let stated = zext_publication_options_t {
                    destination: &x_id,
                    report: &mut report,
                    ..zext_publication_options_t::default()
                };
                let mut bytes = payload();
                assert_eq!(
                    zext_publisher_put(
                        z_publisher_loan(&publisher),
                        z_bytes_move(&mut bytes),
                        core::ptr::null(),
                        &stated
                    ),
                    ZEXT_ERR_UNSUPPORTED
                );
                assert_eq!(report.outcome, ZEXT_SEND_REFUSED);

                #[cfg(feature = "publisher-settings")]
                {
                    use crate::publisher_settings::{
                        zext_publisher_set_settings, zext_publisher_settings,
                        zext_publisher_settings_t, ZEXT_QOS_DESTINATION,
                    };
                    let mut read = zext_publisher_settings_t {
                        struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                        ..zext_publisher_settings_t::default()
                    };
                    assert_eq!(
                        zext_publisher_settings(z_publisher_loan(&publisher), &mut read),
                        Z_OK
                    );
                    assert_eq!(
                        read.allowed_destination,
                        wz_session_core::locality::Locality::Remote as u8,
                        "a publisher for one node reaches none of the session's own"
                    );
                    let any = zext_publisher_settings_t {
                        struct_size: core::mem::size_of::<zext_publisher_settings_t>(),
                        stated: ZEXT_QOS_DESTINATION,
                        allowed_destination: wz_session_core::locality::Locality::Any as u8,
                        ..zext_publisher_settings_t::default()
                    };
                    assert_eq!(
                        zext_publisher_set_settings(z_publisher_loan(&publisher), &any),
                        ZEXT_ERR_UNSUPPORTED,
                        "its reach is not changed"
                    );
                }

                let mut bytes = payload();
                assert_eq!(
                    z_publisher_put(
                        z_publisher_loan(&publisher),
                        z_bytes_move(&mut bytes),
                        core::ptr::null()
                    ),
                    Z_OK
                );
                until("the addressed put", || {
                    !heard_on(&to_x, "demo/addr/both/one").is_empty()
                });
                let after = key("demo/addr/both/after");
                let mut bytes = payload();
                assert_eq!(
                    z_put(zs, &after, z_bytes_move(&mut bytes), core::ptr::null()),
                    Z_OK
                );
                until("the CONTROL", || {
                    !heard_on(&to_y, "demo/addr/both/after").is_empty()
                });
                assert!(
                    heard_on(&to_y, "demo/addr/both/one").is_empty(),
                    "the other node heard no put of a publisher for the first"
                );
                z_publisher_drop(z_publisher_move(&mut publisher));

                // Its matching status counts the one node: nothing matches on a key only the
                // other node subscribes to.
                let (mut plain, code) = declare_for(zs, "demo/addr/y/only", core::ptr::null());
                assert_eq!(code, Z_OK, "no destination is z_declare_publisher");
                until("CONTROL: the plain publisher to match", || matching(&plain));
                z_publisher_drop(z_publisher_move(&mut plain));
                let (mut lonely, code) = declare_for(zs, "demo/addr/y/only", &x_id);
                assert_eq!(code, Z_OK);
                assert!(
                    !matching(&lonely),
                    "the node it is for subscribes to nothing there"
                );
                let mut report = fresh_report();
                let stated = zext_publication_options_t {
                    report: &mut report,
                    ..zext_publication_options_t::default()
                };
                let mut bytes = payload();
                assert_eq!(
                    zext_publisher_put(
                        z_publisher_loan(&lonely),
                        z_bytes_move(&mut bytes),
                        core::ptr::null(),
                        &stated
                    ),
                    Z_OK
                );
                assert_eq!(report.outcome, ZEXT_SEND_HELD_BACK);
                z_publisher_drop(z_publisher_move(&mut lonely));
            }

            for subscriber in &mut subscribers {
                z_subscriber_drop(z_subscriber_move(subscriber));
            }
            close(y);
            close(x);
            close(hub);
        }
    }
}
