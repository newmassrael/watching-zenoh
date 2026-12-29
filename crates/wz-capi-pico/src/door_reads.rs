// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a machine of the additional features reads of the core through the extension interface:
//! the rows the process's runtime lends it, and the program's time base held as the clock its
//! deadlines are kept by.
//!
//! Every item reaches the core through `zext_interface_*` and the time base's C doors alone and
//! holds no state of the core, so both libraries compile this file for themselves: the core, for
//! the stream supervisor it runs, and the doors' library, for the doors that keep a clock or ask
//! the runtime's rows (`scripts/lib/layer_direction_gate.py`'s `BOUNDARY_TOOLKIT`).

/// The rows the process's runtime lends each machine a door makes, as the core reports them
/// (`zext_interface_runtime_facts`), for the door that makes one: from then on the process's
/// limits are taken.
#[cfg(any(
    feature = "e2e-supervision",
    feature = "message-catalog",
    feature = "e2e-sender-demux",
    feature = "instance-key"
))]
pub(crate) fn runtime_facts(
) -> Result<crate::ext_interface::zext_runtime_facts_t, crate::result::ZResult> {
    use crate::ext_interface::{zext_interface_runtime_facts, zext_runtime_facts_t};

    // SAFETY: the struct is integers alone, for which every byte pattern is a value.
    let mut facts: zext_runtime_facts_t = unsafe { core::mem::zeroed() };
    facts.struct_size = core::mem::size_of::<zext_runtime_facts_t>();
    // SAFETY: a local the door may write, its size stated.
    match unsafe { crate::ffi::step(|| zext_interface_runtime_facts(&mut facts)) } {
        crate::result::Z_OK => Ok(facts),
        code => Err(code),
    }
}

/// The time base a door of the additional features is handed, by pointer: the core's loan in a
/// build with the time base's doors, and in one without, where no program can make one, a pointer
/// only ever null. The loan is the core's and of no size in the doors' view, so it is only pointed
/// at.
#[cfg(all(
    feature = "time-base",
    any(
        feature = "e2e-supervision",
        feature = "replay-cache",
        feature = "transfer-receiver",
        all(
            feature = "transfer-endpoint",
            feature = "publication-fallback",
            feature = "face-send-places",
            feature = "link-peer",
            feature = "connectivity"
        )
    )
))]
pub(crate) type TimeBaseLoan = *const crate::time_base::zext_loaned_time_base_t;
/// The time base a door of the additional features is handed, by pointer: the core's loan in a
/// build with the time base's doors, and in one without, where no program can make one, a pointer
/// only ever null. The loan is the core's and of no size in the doors' view, so it is only pointed
/// at.
#[cfg(all(
    not(feature = "time-base"),
    any(
        feature = "e2e-supervision",
        feature = "replay-cache",
        feature = "transfer-receiver",
        all(
            feature = "transfer-endpoint",
            feature = "publication-fallback",
            feature = "face-send-places",
            feature = "link-peer",
            feature = "connectivity"
        )
    )
))]
pub(crate) type TimeBaseLoan = *const core::ffi::c_void;

/// A hold of the program's time base, ended when the door that keeps it goes.
#[cfg(all(
    feature = "time-base",
    any(
        feature = "e2e-supervision",
        feature = "replay-cache",
        feature = "transfer-receiver",
        all(
            feature = "transfer-endpoint",
            feature = "publication-fallback",
            feature = "face-send-places",
            feature = "link-peer",
            feature = "connectivity"
        )
    )
))]
pub(crate) struct HeldTimeBase(crate::time_base::zext_owned_time_base_t);

// SAFETY: a hold is a reference the core counts, read through the core's doors, which any thread
// may call.
#[cfg(all(
    feature = "time-base",
    any(
        feature = "e2e-supervision",
        feature = "replay-cache",
        feature = "transfer-receiver",
        all(
            feature = "transfer-endpoint",
            feature = "publication-fallback",
            feature = "face-send-places",
            feature = "link-peer",
            feature = "connectivity"
        )
    )
))]
unsafe impl Send for HeldTimeBase {}

#[cfg(all(
    feature = "time-base",
    any(
        feature = "e2e-supervision",
        feature = "replay-cache",
        feature = "transfer-receiver",
        all(
            feature = "transfer-endpoint",
            feature = "publication-fallback",
            feature = "face-send-places",
            feature = "link-peer",
            feature = "connectivity"
        )
    )
))]
impl Drop for HeldTimeBase {
    fn drop(&mut self) {
        use crate::time_base::{zext_time_base_drop, zext_time_base_move};
        // SAFETY: the hold this door took, ended once.
        unsafe { zext_time_base_drop(zext_time_base_move(&mut self.0)) };
    }
}

/// What a door of the additional features keeps its deadlines by: the program's time base, held
/// for as long as the door lives, or the host's monotonic clock from the door's creation when the
/// program gives none. Either reads as milliseconds in 32 bits that wrap, the time base's derived
/// by the core.
#[cfg(any(
    feature = "e2e-supervision",
    feature = "replay-cache",
    feature = "transfer-receiver",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
pub(crate) enum Clock {
    #[cfg(feature = "time-base")]
    Program(HeldTimeBase),
    Host(wz_host_sync::Instant),
}

#[cfg(any(
    feature = "e2e-supervision",
    feature = "replay-cache",
    feature = "transfer-receiver",
    all(
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    )
))]
impl Clock {
    /// The clock of `time_base`: a hold of it, or the host's clock from now for a null one.
    /// `Err` with `Z_ERR_NULL` for the gravestone, and in a build without the time base's doors
    /// `crate::result::ZEXT_ERR_UNSUPPORTED` for any time base at all.
    ///
    /// # Safety
    /// `time_base` is null or a loan of a live time base.
    pub(crate) unsafe fn of(time_base: TimeBaseLoan) -> Result<Self, crate::result::ZResult> {
        if time_base.is_null() {
            return Ok(Self::Host(wz_host_sync::Instant::now()));
        }
        #[cfg(feature = "time-base")]
        {
            use crate::ext_interface::zext_interface_time_base_hold;
            // SAFETY: a pointer is all-zero bytes, the gravestone, until the core writes a hold.
            let mut held: crate::time_base::zext_owned_time_base_t = core::mem::zeroed();
            match crate::ffi::step(|| zext_interface_time_base_hold(time_base, &mut held)) {
                crate::result::Z_OK => Ok(Self::Program(HeldTimeBase(held))),
                code => Err(code),
            }
        }
        #[cfg(not(feature = "time-base"))]
        {
            Err(crate::result::ZEXT_ERR_UNSUPPORTED)
        }
    }

    /// Milliseconds in 32 bits that wrap; `None` when the time base cannot be read.
    #[cfg(any(
        feature = "e2e-supervision",
        feature = "replay-cache",
        feature = "transfer-receiver"
    ))]
    pub(crate) fn now(&self) -> Option<u32> {
        match self {
            #[cfg(feature = "time-base")]
            Self::Program(held) => {
                use crate::ext_interface::zext_interface_time_base_now_ms32;
                use crate::time_base::zext_time_base_loan;
                let mut now = 0u32;
                // SAFETY: the hold this clock keeps, and a local the core writes.
                (unsafe {
                    crate::ffi::aside(|| {
                        zext_interface_time_base_now_ms32(zext_time_base_loan(&held.0), &mut now)
                    })
                } == crate::result::Z_OK)
                    .then_some(now)
            }
            // Milliseconds since the creation, in the 32 bits the door compares: the truncation is
            // the wrap it is written to survive.
            Self::Host(origin) => Some(origin.elapsed().as_millis() as u32),
        }
    }

    /// Whole milliseconds in 64 bits, for a door that keeps its times as one count from the
    /// clock's origin; `None` when the time base cannot be read. A transfer endpoint's binding's
    /// alone, so of the library that carries the doors: the one library, or the doors' library of
    /// the two (`wz_additional_library`), and not the core alone.
    #[cfg(all(
        any(not(wz_additional_apart), wz_additional_library),
        feature = "transfer-endpoint",
        feature = "publication-fallback",
        feature = "face-send-places",
        feature = "link-peer",
        feature = "connectivity"
    ))]
    pub(crate) fn now_ms64(&self) -> Option<u64> {
        match self {
            #[cfg(feature = "time-base")]
            Self::Program(held) => {
                use crate::ext_interface::zext_interface_time_base_now_ms64;
                use crate::time_base::zext_time_base_loan;
                let mut now = 0u64;
                // SAFETY: the hold this clock keeps, and a local the core writes.
                (unsafe {
                    crate::ffi::aside(|| {
                        zext_interface_time_base_now_ms64(zext_time_base_loan(&held.0), &mut now)
                    })
                } == crate::result::Z_OK)
                    .then_some(now)
            }
            Self::Host(origin) => {
                Some(u64::try_from(origin.elapsed().as_millis()).unwrap_or(u64::MAX))
            }
        }
    }
}
