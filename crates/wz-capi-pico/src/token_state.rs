// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where a liveliness token stands with the peers of the links it may use (capability
//! `token-state`), wz's own and declared in `zext.h`: a door family of its own, apart from the
//! doors that state a set (`switch-doors`), so a program that reads a token's state without
//! limiting any entity to links has this door alone. The answer names a link by the slot a set
//! names it by (`zext_link_set_t`), which the cooperative engine numbers with its `link-sets`,
//! selected by this capability. The struct is sized by the program (`crate::sized`): judged
//! before anything else, and written no further than its `struct_size`.

use crate::entity_handle::{entity_of, EntityHandle};
pub use crate::link_slots::zext_link_set_t;
use crate::result::{ZResult, ZEXT_ERR_UNSUPPORTED, Z_ERR_NULL, Z_ERR_TRANSPORT_TX_FAILED, Z_OK};
use crate::sized::{Out, SizedOut};

/// A liveliness token's phase, as `zext_liveliness_token_get_state` writes it. A later release may add
/// a phase: a program reads one it does not know as not `ZEXT_TOKEN_ACTIVE`.
pub type zext_token_phase_t = u8;
/// No link the token may use is up: no peer holds it.
pub const ZEXT_TOKEN_PENDING: zext_token_phase_t = 0;
/// A link the token may use is up whose peer is still owed it.
pub const ZEXT_TOKEN_OPENING: zext_token_phase_t = 1;
/// Every link the token may use that is up told its peer of it, one at least.
pub const ZEXT_TOKEN_ACTIVE: zext_token_phase_t = 2;
/// The token's session is closed.
pub const ZEXT_TOKEN_CLOSED: zext_token_phase_t = 3;

/// Where a liveliness token stands with the peers of the links it may use (its set, every link
/// for a token declared with none), as `zext_liveliness_token_get_state` writes it. Sized by the
/// program (`struct_size` first); the whole struct is its base.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_liveliness_token_state_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// Zero; `struct_size` takes 8 bytes on every target (none where a word is 8 bytes).
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// One of the `ZEXT_TOKEN_*` phases.
    pub phase: zext_token_phase_t,
    /// Zero.
    pub reserved: [u8; 7],
    /// The links whose peer holds the token.
    pub told: zext_link_set_t,
    /// Whether a link no slot names holds it.
    pub told_unnamed: bool,
    /// Why a link that owes the token has not taken it: `Z_ERR_TRANSPORT_TX_FAILED` while the
    /// link's replay waits to send again a turn the link refused; `Z_OK` for nothing.
    pub last_error: ZResult,
    /// Zero.
    pub reserved_tail: [u8; 6],
}

// Every member at one offset on every target, and no byte the C struct leaves to padding.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_liveliness_token_state_t, reserved_size) == size_of::<usize>());
    assert!(offset_of!(zext_liveliness_token_state_t, phase) == 8);
    assert!(offset_of!(zext_liveliness_token_state_t, reserved) == 9);
    assert!(offset_of!(zext_liveliness_token_state_t, told) == 16);
    assert!(offset_of!(zext_liveliness_token_state_t, told_unnamed) == 24);
    assert!(offset_of!(zext_liveliness_token_state_t, last_error) == 25);
    assert!(offset_of!(zext_liveliness_token_state_t, reserved_tail) == 26);
    assert!(size_of::<zext_liveliness_token_state_t>() == 32);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_liveliness_token_state_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// A state of nothing told, its reserved bytes zero, which a door's answer is built on.
const UNTOLD: zext_liveliness_token_state_t = zext_liveliness_token_state_t {
    struct_size: 0,
    reserved_size: [0; 8 - core::mem::size_of::<usize>()],
    phase: ZEXT_TOKEN_PENDING,
    reserved: [0; 7],
    told: zext_link_set_t { slots: 0 },
    told_unnamed: false,
    last_error: Z_OK,
    reserved_tail: [0; 6],
};

/// The struct a door writes of the engine's answer: the phase the program branches on read off
/// where the token stands. Owed somewhere is opening, whatever is told elsewhere; told nowhere and
/// owed nowhere is pending.
fn token_state_of(state: wz_capi_port::TokenState) -> zext_liveliness_token_state_t {
    // Both answers are made and one is taken, so the phase costs the read no branch.
    let unowed = if (state.told != 0) | state.told_unnamed {
        ZEXT_TOKEN_ACTIVE
    } else {
        ZEXT_TOKEN_PENDING
    };
    let phase = if state.owed {
        ZEXT_TOKEN_OPENING
    } else {
        unowed
    };
    zext_liveliness_token_state_t {
        phase,
        told: zext_link_set_t { slots: state.told },
        told_unnamed: state.told_unnamed,
        last_error: if state.held_back {
            Z_ERR_TRANSPORT_TX_FAILED
        } else {
            Z_OK
        },
        ..UNTOLD
    }
}

/// The body of `zext_liveliness_token_get_state`: `out` judged first, then the token, then its
/// session, whose close is a phase and not a refusal.
///
/// # Safety
/// `out` must be null or a struct of `struct_size` writable bytes.
unsafe fn token_state(
    token: Option<&EntityHandle>,
    out: *mut zext_liveliness_token_state_t,
) -> ZResult {
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => {
            core::hint::cold_path();
            return code;
        }
    };
    let Some(token) = token else {
        core::hint::cold_path();
        return Z_ERR_NULL;
    };
    let row = token.row();
    // An engine that answers nothing is asked why only then: a session that answers stands.
    // SAFETY: the engine reads its tables and its links, and calls nothing.
    let read = unsafe {
        token.read_engine(|engine| {
            wz_capi_port::SessionApi::token_state(engine, row).ok_or_else(|| {
                if engine.is_in_program_call() {
                    Some(crate::session::refused_in_call())
                } else if wz_capi_port::SessionApi::is_closed(engine) {
                    None
                } else {
                    Some(ZEXT_ERR_UNSUPPORTED)
                }
            })
        })
    };
    match read {
        Some(Ok(state)) => out.put_in_line(|| token_state_of(state)),
        Some(Err(Some(code))) => return code,
        // A session gone is one closed before it.
        Some(Err(None)) | None => out.put(&zext_liveliness_token_state_t {
            phase: ZEXT_TOKEN_CLOSED,
            ..UNTOLD
        }),
    }
    Z_OK
}

/// Where a liveliness token stands with the peers of the links it may use: `ZEXT_TOKEN_PENDING`
/// while no such link is up, `ZEXT_TOKEN_OPENING` while one that is up still owes its peer the
/// token, `ZEXT_TOKEN_ACTIVE` once every one that is up told its peer, and `ZEXT_TOKEN_CLOSED`
/// once its session is closed; `told` names the links whose peer holds it. zenoh-pico sends a
/// token's declaration once and keeps no state of it
/// (`vendor/zenoh-pico/src/net/liveliness.c` @ `z_result_t _z_declare_liveliness_token(`).
///
/// There is no closing phase: a token is retracted by its undeclaration, which takes the handle
/// this reads through, and a session's close holds its lock until its links are gone.
///
/// `Z_OK` and the state; `Z_ERR_NULL` for a NULL `out` or token; `Z_EINVAL` for a
/// `struct_size` short of the struct; `ZEXT_ERR_UNSUPPORTED` for an engine that keeps no such
/// record. A refusal writes nothing.
///
/// # Safety
/// `token` must be null or a live loaned token; `out` null or a struct of `struct_size` writable
/// bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_liveliness_token_get_state(
    token: *const crate::liveliness::z_loaned_liveliness_token_t,
    out: *mut zext_liveliness_token_state_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { token_state(entity_of(token.cast()), out) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Z_EINVAL;
    use crate::sized::a_short_struct_is_refused_untouched;

    /// The phase is read off where the token stands: owed anywhere is opening, whatever is told
    /// elsewhere; told nowhere and owed nowhere pending; told and owed nowhere active; a refused
    /// send is the error and nothing else is. Turned red by a phase that reads `told` before
    /// `owed`, or an error written for a link that refused nothing.
    #[test]
    fn a_tokens_phase_is_read_off_where_it_stands() {
        use wz_capi_port::TokenState;
        let nowhere = TokenState::default();
        assert_eq!(token_state_of(nowhere).phase, ZEXT_TOKEN_PENDING);
        let told = TokenState {
            told: 1 << 2,
            ..nowhere
        };
        let state = token_state_of(told);
        assert_eq!(
            (state.phase, state.told.slots, state.last_error),
            (ZEXT_TOKEN_ACTIVE, 1 << 2, Z_OK)
        );
        let in_a_group = TokenState {
            told_unnamed: true,
            ..nowhere
        };
        assert_eq!(token_state_of(in_a_group).phase, ZEXT_TOKEN_ACTIVE);
        let owed = TokenState { owed: true, ..told };
        assert_eq!(token_state_of(owed).phase, ZEXT_TOKEN_OPENING);
        assert_eq!(token_state_of(owed).last_error, Z_OK);
        let held = TokenState {
            held_back: true,
            ..owed
        };
        assert_eq!(token_state_of(held).last_error, Z_ERR_TRANSPORT_TX_FAILED);
        assert_eq!(token_state_of(held).told.slots, 1 << 2);
    }

    /// The token state door refuses a struct short of the struct `Z_EINVAL` and one of no token
    /// `Z_ERR_NULL`, writing nothing. Turned red by a door that reads the token first.
    #[test]
    fn the_token_state_door_refuses_a_short_struct_or_no_token() {
        let door = |at: *mut zext_liveliness_token_state_t| {
            // SAFETY: a null token is the case under test; `at` is null or the test's struct.
            unsafe { zext_liveliness_token_get_state(core::ptr::null(), at) }
        };
        a_short_struct_is_refused_untouched::<zext_liveliness_token_state_t, _>(door, Z_EINVAL);
        let mut out = zext_liveliness_token_state_t {
            struct_size: core::mem::size_of::<zext_liveliness_token_state_t>(),
            phase: 0xA5,
            told: zext_link_set_t { slots: 0xA5 },
            told_unnamed: true,
            last_error: 7,
            ..UNTOLD
        };
        let before = out;
        assert_eq!(door(&mut out), Z_ERR_NULL, "no token");
        assert_eq!(out, before, "a refusal writes nothing");
        assert_eq!(door(core::ptr::null_mut()), Z_ERR_NULL, "no struct");
    }

    /// The door over sessions of the cooperative engine, which numbers its links; the sessions
    /// and a token limited to a set are opened by the doors of `switch-doors`
    /// (`crate::link_sets`'s tests).
    #[cfg(all(
        feature = "switch-doors",
        feature = "peer",
        feature = "config-policy",
        feature = "config-limits",
        feature = "app-transport",
        feature = "session-step",
        feature = "config-drive",
        feature = "multi-thread",
        feature = "connectivity",
        feature = "time-base"
    ))]
    mod sessions {
        use super::*;
        use crate::link_sets::tests::sessions::{key, open, World};
        use crate::link_sets::{
            zext_liveliness_declare_token, zext_liveliness_token_options_t, DeclareOptions,
        };
        use crate::liveliness::{
            z_liveliness_token_drop, z_liveliness_token_loan, z_liveliness_token_move,
            z_owned_liveliness_token_t,
        };
        use crate::{z_session_loan, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY};

        /// What `token` reads now, `Z_OK` expected.
        unsafe fn token_reads(token: &z_owned_liveliness_token_t) -> zext_liveliness_token_state_t {
            let mut out = zext_liveliness_token_state_t {
                struct_size: core::mem::size_of::<zext_liveliness_token_state_t>(),
                phase: 0xA5,
                told: zext_link_set_t { slots: u64::MAX },
                told_unnamed: true,
                last_error: 7,
                ..UNTOLD
            };
            assert_eq!(
                zext_liveliness_token_get_state(z_liveliness_token_loan(token), &mut out),
                Z_OK
            );
            out
        }

        /// A token on `keyexpr` of the session `zs`, limited to `links` when it is given.
        unsafe fn token_on(
            zs: *const crate::z_loaned_session_t,
            keyexpr: &'static str,
            links: Option<&zext_link_set_t>,
        ) -> z_owned_liveliness_token_t {
            let ext = links.map(|links| zext_liveliness_token_options_t::on(*links));
            let mut token: z_owned_liveliness_token_t = core::mem::zeroed();
            assert_eq!(
                zext_liveliness_declare_token(
                    zs,
                    &mut token,
                    &key(keyexpr),
                    core::ptr::null(),
                    ext.as_ref().map_or(core::ptr::null(), core::ptr::from_ref),
                ),
                Z_OK
            );
            token
        }

        /// The listener's token is pending while no link is up and active, told on the listener's
        /// port (its listen row's slot), once the dialler's link is; its token limited to the first
        /// connect row's slot, which names no link of the listener, stays pending; the dialler's
        /// token is active on its connect row's slot; and once the
        /// listener's session is closed its token reads closed. Turned red by a link counted that
        /// the token's set does not admit, a token read active before its link's replay reached it
        /// (`StandingToken::told`), or a closed session read as a refusal.
        #[test]
        fn a_token_is_pending_until_a_link_it_may_use_tells_its_peer() {
            let world = World::new();
            // SAFETY: every pointer is to a live value of this frame; each owned block starts
            // null and is dropped once below.
            unsafe {
                let mut listener = open(&world, Z_CONFIG_LISTEN_KEY, c"on");
                let slot_0 = zext_link_set_t { slots: 1 };
                let mut on_port = token_on(z_session_loan(&*listener), "demo/state/port", None);
                let mut on_dial =
                    token_on(z_session_loan(&*listener), "demo/state/dial", Some(&slot_0));
                let pending = token_reads(&on_port);
                assert_eq!(
                    (pending.phase, pending.told.slots, pending.told_unnamed),
                    (ZEXT_TOKEN_PENDING, 0, false),
                    "no link is up"
                );
                assert_eq!(pending.last_error, Z_OK);
                let dialler = open(&world, Z_CONFIG_CONNECT_KEY, c"on");
                let mut dialled = token_on(z_session_loan(&*dialler), "demo/state/dialled", None);
                world.turns_until("the listener's port to tell its token", || {
                    token_reads(&on_port).phase == ZEXT_TOKEN_ACTIVE
                });
                assert_eq!(
                    token_reads(&on_port).told.slots,
                    1 << wz_session_core::link_restriction::LISTENER_SLOTS.start,
                    "the port is its listen row's slot"
                );
                assert_eq!(
                    token_reads(&on_dial).phase,
                    ZEXT_TOKEN_PENDING,
                    "no link of its set is up"
                );
                world.turns_until("the dialled link to tell the dialler's token", || {
                    token_reads(&dialled).phase == ZEXT_TOKEN_ACTIVE
                });
                assert_eq!(
                    token_reads(&dialled).told.slots,
                    1 << wz_session_core::link_restriction::DIAL_SLOTS.start,
                    "the dialled link is its connect row's slot"
                );
                assert_eq!(world.close(&mut listener), Z_OK);
                let closed = token_reads(&on_port);
                assert_eq!((closed.phase, closed.told.slots), (ZEXT_TOKEN_CLOSED, 0));
                for token in [&mut on_port, &mut on_dial, &mut dialled] {
                    z_liveliness_token_drop(z_liveliness_token_move(token));
                }
                world.end([dialler, listener]);
            }
        }
    }
}
