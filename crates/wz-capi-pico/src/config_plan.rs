// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_config_get_plan` (`zext.h`): the bytes an open of a config takes, and each limit that
//! refuses it, asked without opening anything. The config's own open is run
//! (`crate::session::plan_open`) with `OpenMeasure` for the memory of its session, so the answer
//! is what `z_open` would ask and no reckoning of this module's.

#[cfg(any(wz_plan_record, test))]
mod record;

use core::alloc::Layout;
use core::cell::Cell;
use core::ffi::c_char;
use core::mem::size_of;
use core::ptr::NonNull;

use wz_capi_coop::arena::{ArenaMemory, ArenaRefused};
use wz_capi_coop::OpenError;
use wz_session_core::limit_binding::UnlentRows;

use crate::abi::{handle_at, z_loaned_config_t};
use crate::config::ConfigState;
use crate::ffi::guarded;
use crate::open_purpose::OpenOf;
use crate::process_pool::{Held, HELD};
use crate::result::{ZResult, Z_ERR_GENERIC, Z_ERR_NULL, Z_OK};
use crate::sized::{Out, SizedOut};

/// The violations a plan holds the words of; it counts every one.
pub const ZEXT_CONFIG_PLAN_VIOLATIONS: usize = 10;
/// The bytes of a violation's limit id, its NUL among them.
pub const ZEXT_LIMIT_ID_BYTES: usize = 48;

// The session's one refusal and each held value have a place.
const _: () = assert!(HELD < ZEXT_CONFIG_PLAN_VIOLATIONS);

/// A limit that refuses the open of a config.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_limit_violation_t {
    /// The limit's id as its declaration spells it, NUL-terminated.
    pub limit: [c_char; ZEXT_LIMIT_ID_BYTES],
    /// What the config states.
    pub stated: usize,
    /// The most that is held.
    pub bound: usize,
}

impl zext_limit_violation_t {
    const NONE: Self = Self {
        limit: [0; ZEXT_LIMIT_ID_BYTES],
        stated: 0,
        bound: 0,
    };
}

// A plan holds an array of it, so a member more would move what a program reads after it.
const _: () = assert!(
    size_of::<zext_limit_violation_t>() == 48 + 2 * size_of::<usize>()
        && ZEXT_CONFIG_PLAN_VIOLATIONS == 10,
    "the header fixes the size of a violation and how many a plan holds"
);

/// What an open of a config takes, and the limits that refuse it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_config_plan_t {
    /// The bytes of the struct the program was compiled with; the door sets it to the bytes it
    /// wrote.
    pub struct_size: usize,
    /// The one block the open asks for its session, 0 where a limit refuses it one.
    pub session_bytes: usize,
    /// The alignment it asks the block on.
    pub session_align: usize,
    /// The bytes of a region of the program's that holds the session wherever it starts, the
    /// library's head among them, 0 in a build without `object-pool-region`.
    pub region_bytes: usize,
    /// The alignment the library lays the head and the session on in the region, whose base need not
    /// be on it.
    pub region_align: usize,
    /// What the process pools take, reserved by the program or by its first object.
    pub object_pool_bytes: usize,
    /// How many limits refuse the open, the first of them below.
    pub violations: usize,
    pub violation: [zext_limit_violation_t; ZEXT_CONFIG_PLAN_VIOLATIONS],
}

// SAFETY: `#[repr(C)]` with `struct_size` first.
unsafe impl SizedOut for zext_config_plan_t {
    const BASE: usize = size_of::<Self>();
}

impl zext_config_plan_t {
    const NONE: Self = Self {
        struct_size: 0,
        session_bytes: 0,
        session_align: 0,
        region_bytes: 0,
        region_align: 0,
        object_pool_bytes: 0,
        violations: 0,
        violation: [zext_limit_violation_t::NONE; ZEXT_CONFIG_PLAN_VIOLATIONS],
    };

    /// The block the open asked for its session.
    fn session(&mut self, block: Layout) {
        self.session_bytes = block.size();
        self.session_align = block.align();
        #[cfg(feature = "object-pool-region")]
        if let Some((bytes, align)) = crate::session_region::region_for(block) {
            self.region_bytes = bytes;
            self.region_align = align;
        }
    }

    /// `past` refuses the open: written while there is room for it, and counted.
    fn violated(&mut self, past: LimitPast) {
        if let Some(at) = self.violation.get_mut(self.violations) {
            let mut limit = [0; ZEXT_LIMIT_ID_BYTES];
            // The last byte stays the NUL: an id is ASCII and shorter than the field.
            for (cell, byte) in limit
                .iter_mut()
                .zip(past.limit.bytes())
                .take(ZEXT_LIMIT_ID_BYTES - 1)
            {
                *cell = byte as c_char;
            }
            *at = zext_limit_violation_t {
                limit,
                stated: past.stated,
                bound: past.bound,
            };
        }
        self.violations = self.violations.saturating_add(1);
    }
}

/// A limit that refuses an open: its id, what was stated and the most that is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LimitPast {
    limit: &'static str,
    stated: usize,
    bound: usize,
}

/// What the plan of an open records of it (`crate::open_purpose`): the memory the open asks for its
/// session, which gives none, the limit that refused it one, and the held values its config states.
pub(crate) struct OpenMeasure {
    asked: Cell<Option<Layout>>,
    past: Cell<Option<LimitPast>>,
    held: Cell<Option<Held>>,
}

// SAFETY: a measure is a plan's own, reached by the open the plan runs and returned from before it
// is read, on the plan's thread alone; it gives out no memory, so nothing the open made keeps it.
unsafe impl Sync for OpenMeasure {}

impl OpenMeasure {
    const fn new() -> Self {
        Self {
            asked: Cell::new(None),
            past: Cell::new(None),
            held: Cell::new(None),
        }
    }

    /// The held values the open's config states.
    pub(crate) fn held(&self, held: Held) {
        self.held.set(Some(held));
    }

    /// The engine refused the open.
    pub(crate) fn refused(&self, refused: &OpenError) {
        if let OpenError::Arena(ArenaRefused::Limit { limit, why }) = refused {
            let (stated, bound) = match *why {
                UnlentRows::OverCeiling { value, ceiling } => (value, ceiling),
                UnlentRows::NoCeiling => (0, 0),
            };
            self.past.set(Some(LimitPast {
                limit: limit.name(),
                stated,
                bound,
            }));
        }
    }

    /// The plan of the open this measured, which answered `code`: the open's own code where
    /// neither its session's block nor a limit is what ended it.
    fn plan(&self, code: ZResult) -> Result<zext_config_plan_t, ZResult> {
        let mut plan = zext_config_plan_t::NONE;
        match (self.asked.get(), self.past.get()) {
            (Some(block), _) => plan.session(block),
            (None, Some(past)) => plan.violated(past),
            // The measure gives no memory, so an open over it opens nothing.
            (None, None) if code == Z_OK => return Err(Z_ERR_GENERIC),
            (None, None) => return Err(code),
        }
        if let Some(held) = self.held.get() {
            crate::process_pool::each_held_past(&held, |limit, stated, bound| {
                plan.violated(LimitPast {
                    limit,
                    stated,
                    bound,
                });
            });
        }
        plan.object_pool_bytes = crate::process_pool::reserved_bytes();
        Ok(plan)
    }
}

impl ArenaMemory for OpenMeasure {
    fn reserve(&self, layout: Layout) -> Option<NonNull<u8>> {
        self.asked.set(Some(layout));
        None
    }

    unsafe fn release(&self, _base: NonNull<u8>, _layout: Layout) {}
}

/// What an open of `config` takes of the program's memory, and each limit that refuses it, in
/// `out`: the config is read as `z_open` reads it and is neither consumed nor changed, and nothing
/// is opened, bound, joined or dialled. `Z_OK` with the plan, whose `violations` is not 0 where a
/// limit refuses the open; `Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for a `struct_size` short
/// of the struct; the code `z_open` answers for a config it refuses for anything else. A refusal
/// writes nothing.
///
/// # Safety
/// `config` is null or a live loaned config nothing changes during the call; `out` is null or a
/// struct of `struct_size` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_config_get_plan(
    config: *const z_loaned_config_t,
    out: *mut zext_config_plan_t,
) -> ZResult {
    guarded(|| {
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        // SAFETY: the caller's: `config` is null or a live loaned config.
        let config = unsafe { handle_at::<z_loaned_config_t, ConfigState>(config) };
        let Some(config) = config.and_then(|config| NonNull::new(config.cast_mut())) else {
            return Z_ERR_NULL;
        };
        // SAFETY: the caller's: the config is live and unchanged for the call.
        let planned = unsafe { plan_of(config) };
        // What the open told the library's log is handed on as it returns, as `z_open` does.
        wz_session_core::diag::flush();
        match planned {
            Ok(plan) => {
                out.put(&plan);
                Z_OK
            }
            Err(code) => code,
        }
    })
}

/// The plan of an open of `config`, or the code `z_open` answers.
///
/// # Safety
/// `config` is live and unchanged for the call.
unsafe fn plan_of(config: NonNull<ConfigState>) -> Result<zext_config_plan_t, ZResult> {
    let measure = OpenMeasure::new();
    // SAFETY: the open this is handed to ends before this returns, holding nothing of it: the
    // measure gives no memory for anything to give back (`OpenMeasure`).
    let lent: &'static OpenMeasure = unsafe { NonNull::from(&measure).as_ref() };
    // SAFETY: the caller's, for the config the open is lent.
    let code = unsafe {
        crate::session::plan_open(OpenOf::Plan {
            config,
            measure: lent,
        })
    };
    measure.plan(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_EINVAL;
    use wz_capi_coop::arena::ArenaLimit;

    pub(super) fn loaned(cfg: &ConfigState) -> z_loaned_config_t {
        z_loaned_config_t {
            handle: core::ptr::from_ref(cfg).cast_mut().cast(),
            _pad: [core::ptr::null_mut(); 3],
        }
    }

    pub(super) fn asked(config: *const z_loaned_config_t) -> (ZResult, zext_config_plan_t) {
        let mut out = zext_config_plan_t {
            struct_size: size_of::<zext_config_plan_t>(),
            ..zext_config_plan_t::NONE
        };
        // SAFETY: `config` is null or a live local, `out` a live local.
        let code = unsafe { zext_config_get_plan(config, &mut out) };
        (code, out)
    }

    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    fn listening(locator: &str) -> ConfigState {
        let mut cfg = ConfigState::default();
        assert_eq!(cfg.insert(crate::Z_CONFIG_LISTEN_KEY, locator), Z_OK);
        cfg
    }

    /// The id a violation names.
    fn id(violation: &zext_limit_violation_t) -> &str {
        // SAFETY: the field holds a NUL within its bytes.
        unsafe { core::ffi::CStr::from_ptr(violation.limit.as_ptr()) }
            .to_str()
            .expect("an id is ASCII")
    }

    /// A null argument, a config whose handle is null and a struct a byte short are refused, and
    /// what was there stays. Turned red by a door that reads before it judges.
    #[test]
    fn the_plan_door_refuses_what_it_cannot_read() {
        let unset = z_loaned_config_t {
            handle: core::ptr::null_mut(),
            _pad: [core::ptr::null_mut(); 3],
        };
        for config in [core::ptr::null(), core::ptr::from_ref(&unset)] {
            let (code, out) = asked(config);
            assert_eq!(code, Z_ERR_NULL, "{config:?}");
            assert_eq!(out.session_bytes, 0);
        }
        let cfg = ConfigState::default();
        let config = loaned(&cfg);
        // SAFETY: the config is a live local.
        assert_eq!(
            unsafe { zext_config_get_plan(&config, core::ptr::null_mut()) },
            Z_ERR_NULL
        );
        crate::sized::a_short_struct_is_refused_untouched::<zext_config_plan_t, _>(
            // SAFETY: the config is a live local and `out` the check's struct.
            |out| unsafe { zext_config_get_plan(&config, out) },
            Z_EINVAL,
        );
    }

    /// A plan asks no memory before it has read its config, whose block an open may take then: what
    /// it states is all its open asks. Turned red by a plan that takes a session's block, which its
    /// measure would not count.
    #[cfg(wz_open_ahead)]
    #[test]
    fn a_plan_takes_no_block_before_its_config_is_read() {
        use crate::session::open_ahead_tests::READS;
        let mut cfg = ConfigState::default();
        let dials = (crate::Z_CONFIG_CONNECT_KEY, "tcp/127.0.0.1:7447");
        assert_eq!(cfg.insert(dials.0, dials.1), Z_OK);
        READS.take();
        let (code, out) = asked(&loaned(&cfg));
        assert_eq!(code, Z_OK);
        assert!(out.session_bytes > 0, "CONTROL: the plan ran the open");
        assert_eq!(READS.take(), [false]);
    }

    /// A config `z_open`'s reading refuses is refused a plan with the same code, and nothing is
    /// written. Turned red by a plan of a config no session opens from.
    #[test]
    fn a_config_the_open_refuses_is_refused_a_plan() {
        let mut cfg = ConfigState::default();
        assert_eq!(cfg.insert(crate::Z_CONFIG_MODE_KEY, "neither"), Z_OK);
        let mut stated = crate::config_limits::Stated::OPENING;
        let open = crate::session::open_config(&cfg);
        let mut endpoints = crate::session::ReadEndpoints::unread();
        let refused = crate::session::read_open(&cfg, &open, &mut endpoints, stated.at())
            .err()
            .map(crate::session::OpenRefused::code);
        assert!(refused.is_some(), "CONTROL: the open refuses the mode");
        let (code, out) = asked(&loaned(&cfg));
        assert_eq!(Some(code), refused);
        assert_eq!(out.struct_size, size_of::<zext_config_plan_t>());
        assert_eq!((out.session_bytes, out.violations), (0, 0));
    }

    /// The plan of a config that opens is the block an open asks, the same at each asking, and the
    /// config is left as it was. Turned red by a plan that ends before the session's memory, or one
    /// that takes the config.
    #[cfg(all(feature = "peer", feature = "link-tcp"))]
    #[test]
    fn a_plan_states_the_block_an_open_asks_and_leaves_the_config() {
        let cfg = listening("tcp/127.0.0.1:7447");
        let config = loaned(&cfg);
        let (code, plan) = asked(&config);
        assert_eq!(code, Z_OK);
        assert!(plan.session_bytes > 0);
        assert!(plan.session_align.is_power_of_two());
        assert!(plan.object_pool_bytes > 0, "the pools are reserved");
        #[cfg(feature = "object-pool-region")]
        assert!(
            plan.region_bytes
                >= plan.session_bytes + crate::session_region::ZEXT_SESSION_REGION_HEAD_BYTES
        );
        #[cfg(not(feature = "object-pool-region"))]
        assert_eq!((plan.region_bytes, plan.region_align), (0, 0));
        assert_eq!(asked(&config), (Z_OK, plan), "asked again");
    }

    /// A limit the engine refuses an arena for is a violation, by its id, with what was stated
    /// and the most held, and no session is sized. Any other refusal is the open's code. Turned
    /// red by a plan that answers the code where a limit is what refused.
    #[test]
    fn a_limit_the_engine_refuses_is_a_violation() {
        let measure = OpenMeasure::new();
        measure.refused(&OpenError::Arena(ArenaRefused::Limit {
            limit: ArenaLimit::MaxFaces,
            why: UnlentRows::OverCeiling {
                value: 9,
                ceiling: 4,
            },
        }));
        let plan = measure
            .plan(crate::result::Z_ERR_CONFIG_INVALID_VALUE)
            .expect("a limit is a violation of the plan");
        assert_eq!((plan.session_bytes, plan.violations), (0, 1));
        let [first, rest @ ..] = &plan.violation;
        assert_eq!((id(first), first.stated, first.bound), ("MAX_FACES", 9, 4));
        assert!(rest.iter().all(|row| *row == zext_limit_violation_t::NONE));

        let other = OpenMeasure::new();
        other.refused(&OpenError::HeapRefused);
        assert_eq!(
            other.plan(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY),
            Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(other.plan(Z_OK), Err(Z_ERR_GENERIC));
    }

    /// Violations past the plan's places are counted and not written, and an id as long as the
    /// field is cut before its NUL. Turned red by a write past either.
    #[test]
    fn violations_past_the_places_are_counted() {
        const LONG: &str = "A_LIMIT_WHOSE_ID_IS_LONGER_THAN_THE_FIELD_THAT_HOLDS_IT";
        let mut plan = zext_config_plan_t::NONE;
        for stated in 0..ZEXT_CONFIG_PLAN_VIOLATIONS + 2 {
            plan.violated(LimitPast {
                limit: LONG,
                stated,
                bound: 0,
            });
        }
        assert_eq!(plan.violations, ZEXT_CONFIG_PLAN_VIOLATIONS + 2);
        for (at, row) in plan.violation.iter().enumerate() {
            assert_eq!(row.stated, at);
            assert_eq!(Some(id(row)), LONG.get(..ZEXT_LIMIT_ID_BYTES - 1));
        }
    }
}
