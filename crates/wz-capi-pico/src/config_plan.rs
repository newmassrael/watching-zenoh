// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `zext_config_get_plan` (`zext.h`): the bytes an open of a config takes, and each limit that
//! refuses it, asked without opening anything. The config's own open is measured
//! (`crate::open_measure`), so the answer is what `z_open` would ask and no reckoning of this
//! module's.

#[cfg(any(wz_plan_record, test))]
mod record;

use core::alloc::Layout;
use core::ffi::c_char;
use core::mem::size_of;

use wz_session_core::limit_binding::UnlentRows;

use crate::abi::z_loaned_config_t;
use crate::ffi::guarded;
use crate::open_measure::{measured, OpenMeasure};
use crate::process_pool::HELD;
use crate::result::{ZResult, Z_OK};
use crate::sized::Out;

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
    /// What the config states.
    pub stated: usize,
    /// The most that is held.
    pub bound: usize,
    /// The limit's id as its declaration spells it, NUL-terminated.
    pub limit: [c_char; ZEXT_LIMIT_ID_BYTES],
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
crate::sized::sized_out!(unsafe zext_config_plan_t);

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

    /// The limit `id` refuses the open, which states `stated` of it where `bound` is held:
    /// written while there is room for it, and counted.
    fn violated(&mut self, id: &str, stated: usize, bound: usize) {
        if let Some(at) = self.violation.get_mut(self.violations) {
            let mut limit = [0; ZEXT_LIMIT_ID_BYTES];
            // The last byte stays the NUL: an id is ASCII and shorter than the field.
            for (cell, byte) in limit
                .iter_mut()
                .zip(id.bytes())
                .take(ZEXT_LIMIT_ID_BYTES - 1)
            {
                *cell = byte as c_char;
            }
            *at = zext_limit_violation_t {
                limit,
                stated,
                bound,
            };
        }
        self.violations = self.violations.saturating_add(1);
    }
}

/// The plan of the open `measure` measured, which answered `code`: the open's own code where neither
/// its session's block nor a limit is what ended it.
fn plan_of(measure: &OpenMeasure, code: ZResult) -> Result<zext_config_plan_t, ZResult> {
    let mut plan = zext_config_plan_t::NONE;
    match (measure.block(code), measure.past()) {
        (Ok(block), _) => plan.session(block),
        (Err(_), Some((limit, why))) => {
            let (stated, bound) = match why {
                UnlentRows::OverCeiling { value, ceiling } => (value, ceiling),
                UnlentRows::NoCeiling => (0, 0),
            };
            plan.violated(limit.name(), stated, bound);
        }
        (Err(code), None) => return Err(code),
    }
    if let Some(held) = measure.stated() {
        crate::process_pool::each_held_past(&held, |limit, stated, bound| {
            plan.violated(limit, stated, bound);
        });
    }
    plan.object_pool_bytes = crate::process_pool::reserved_bytes();
    Ok(plan)
}

/// What an open of `config` takes of the program's memory, and each limit that refuses it, in
/// `out`: the config is read as `z_open` reads it and is neither consumed nor changed, and nothing
/// is opened, bound, joined or dialled. `Z_OK` with the plan, whose `violations` is not 0 where a
/// limit refuses the open; `Z_ERR_NULL` for a NULL argument; `Z_EINVAL` for a `struct_size` short
/// of the base; the code `z_open` answers for a config it refuses for anything else. A refusal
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
        let _told = crate::ffi::HandsOn;
        let out = match Out::of(out) {
            Ok(out) => out,
            Err(code) => return code,
        };
        // SAFETY: the caller's.
        match unsafe { measured(config) }.and_then(|(measure, code)| plan_of(&measure, code)) {
            Ok(plan) => {
                out.put(&plan);
                Z_OK
            }
            Err(code) => code,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ConfigState;
    use crate::result::{Z_EINVAL, Z_ERR_GENERIC, Z_ERR_NULL};
    use wz_capi_coop::arena::{ArenaLimit, ArenaRefused};
    use wz_capi_coop::OpenError;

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
            plan.region_bytes > plan.session_bytes,
            "the record beside it"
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
        let plan = plan_of(&measure, crate::result::Z_ERR_CONFIG_INVALID_VALUE)
            .expect("a limit is a violation of the plan");
        assert_eq!((plan.session_bytes, plan.violations), (0, 1));
        let [first, rest @ ..] = &plan.violation;
        assert_eq!((id(first), first.stated, first.bound), ("MAX_FACES", 9, 4));
        assert!(rest.iter().all(|row| *row == zext_limit_violation_t::NONE));

        let other = OpenMeasure::new();
        other.refused(&OpenError::HeapRefused);
        assert_eq!(
            plan_of(&other, crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY),
            Err(crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)
        );
        assert_eq!(plan_of(&other, Z_OK), Err(Z_ERR_GENERIC));
    }

    /// Violations past the plan's places are counted and not written, and an id as long as the
    /// field is cut before its NUL. Turned red by a write past either.
    #[test]
    fn violations_past_the_places_are_counted() {
        const LONG: &str = "A_LIMIT_WHOSE_ID_IS_LONGER_THAN_THE_FIELD_THAT_HOLDS_IT";
        let mut plan = zext_config_plan_t::NONE;
        for stated in 0..ZEXT_CONFIG_PLAN_VIOLATIONS + 2 {
            plan.violated(LONG, stated, 0);
        }
        assert_eq!(plan.violations, ZEXT_CONFIG_PLAN_VIOLATIONS + 2);
        for (at, row) in plan.violation.iter().enumerate() {
            assert_eq!(row.stated, at);
            assert_eq!(Some(id(row)), LONG.get(..ZEXT_LIMIT_ID_BYTES - 1));
        }
    }
}
