// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publisher gated on each unicast link by a history queryable of its own session
//! (`publisher-link-gate`), wz's own and declared in `zext.h`: the queryable its declaring door
//! names (`zext_publisher_options_t`'s `history_gate`), resolved to its declaration as the door
//! is called, the gate handed to the engine once the publisher's filter is declared, and what a
//! program reads back of it (`zext_publisher_get_link_gate`). The engine keeps the gates
//! (`wz_capi_port::SessionApi::gate_write_filter`); this module only names them.

use core::ffi::c_void;

use wz_capi_port::EntityRow;

use crate::result::{ZResult, Z_EINVAL, Z_ERR_NULL, Z_ERR_SESSION_CLOSED, Z_OK};
use crate::session::{z_loaned_session_t, EngineHold};
use crate::sized::{Out, SizedOut};
use crate::write_filter::FilterOn;

/// The declaration of the queryable `history` points at, on the session `zs` names: none for a
/// null pointer; `Z_ERR_NULL` for a gate stated on no session; `Z_EINVAL` for a queryable that no
/// longer stands or is another session's, whose answers could never reach this publisher's links.
///
/// # Safety
/// `zs` is null or a live loaned session, and `history` null or a live loaned queryable.
pub(crate) unsafe fn history_on(
    zs: *const z_loaned_session_t,
    history: *const c_void,
) -> Result<Option<EntityRow>, ZResult> {
    if history.is_null() {
        return Ok(None);
    }
    // SAFETY: the caller's.
    let Some(session) = (unsafe { crate::session::session_handle(zs) }) else {
        return Err(Z_ERR_NULL);
    };
    // SAFETY: the caller's: a loaned queryable's block holds an entity's handle.
    let Some(queryable) = (unsafe { crate::entity_handle::entity_of(history) }) else {
        return Err(Z_EINVAL);
    };
    if !EngineHold::ptr_eq(queryable.engine(), crate::session::engine_held(session)) {
        return Err(Z_EINVAL);
    }
    Ok(Some(queryable.row()))
}

/// Gate the publisher whose filter `filter` names by the queryable `history` names, or answer
/// why the engine would not: one that keeps no gate, or a session whose config states no wait
/// (`zext/publisher-link-gate-ms`), `ZEXT_ERR_UNSUPPORTED`; a session closed meanwhile, or a
/// queryable undeclared meanwhile, `Z_ERR_GENERIC`; a session whose table of history queryables is
/// full, `Z_ERR_SYSTEM_OUT_OF_MEMORY` (`crate::refusal::refusal_code`, as a write filter's).
pub(crate) fn gate(filter: FilterOn<'_>, history: EntityRow) -> Result<(), ZResult> {
    EngineHold::as_ref(filter.engine)
        .gate_write_filter(filter.filter.id(), history)
        .map_err(|refused| crate::refusal::refusal_code(refused, crate::refusal::Door::WriteFilter))
}

/// What `zext_publisher_get_link_gate` writes of a publisher's gate. Sized by the program
/// (`struct_size` first); the whole struct is its base.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct zext_link_gate_t {
    /// The bytes of the struct the program was compiled with; the bytes written, once written.
    pub struct_size: usize,
    /// Zero: with it `struct_size` takes 8 bytes on every target; no byte on a 64-bit one.
    pub reserved_size: [u8; 8 - core::mem::size_of::<usize>()],
    /// The puts and deletes the gate kept off a link while it was closed, one for each link a
    /// write was kept off, since the publisher was declared.
    pub held_back: u64,
    /// Whether the publisher was declared with a gate.
    pub gated: bool,
    /// Whether its history queryable was undeclared while the publisher stands: no answer opens
    /// a gate since, and a link that comes up afterwards opens by the session's wait alone.
    pub history_gone: bool,
    /// Zero: the bytes a C compiler would pad the struct with, named.
    pub reserved_tail: [u8; 6],
}

// The layout `zext.h` declares, the same on every target.
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(zext_link_gate_t, held_back) == 8);
    assert!(offset_of!(zext_link_gate_t, gated) == 16);
    assert!(offset_of!(zext_link_gate_t, history_gone) == 17);
    assert!(offset_of!(zext_link_gate_t, reserved_tail) == 18);
    assert!(size_of::<zext_link_gate_t>() == 24);
};

// SAFETY: `#[repr(C)]`, `struct_size` first.
unsafe impl SizedOut for zext_link_gate_t {
    const BASE: usize = core::mem::size_of::<Self>();
}

/// The body of `zext_publisher_get_link_gate`: `out` judged first, then the publisher, then the
/// engine's report.
///
/// # Safety
/// `out` must be null or a struct of `struct_size` writable bytes.
unsafe fn link_gate(filter: Option<FilterOn<'_>>, out: *mut zext_link_gate_t) -> ZResult {
    // SAFETY: the caller's.
    let out = match unsafe { Out::of(out) } {
        Ok(out) => out,
        Err(code) => return code,
    };
    let Some(filter) = filter else {
        return Z_ERR_NULL;
    };
    let engine = EngineHold::as_ref(filter.engine);
    if engine.is_closed() {
        return Z_ERR_SESSION_CLOSED;
    }
    let report = engine.write_filter_gate_report(filter.filter.id());
    out.put(&zext_link_gate_t {
        struct_size: 0,
        reserved_size: [0; 8 - core::mem::size_of::<usize>()],
        held_back: report.map_or(0, |report| report.held_back),
        gated: report.is_some(),
        history_gone: report.is_some_and(|report| report.history_gone),
        reserved_tail: [0; 6],
    });
    Z_OK
}

/// What a publisher's gate did (`zext_link_gate_t`): whether it was declared with one, the puts
/// and deletes the gate kept off a link while it was closed, and whether its history queryable
/// was undeclared before it. A publisher declared with no gate answers `Z_OK` with `gated` false
/// and nothing held back.
///
/// `Z_OK`; `Z_ERR_NULL` for a NULL `out` or publisher; `Z_EINVAL` for a `struct_size` short of
/// the struct; `Z_ERR_SESSION_CLOSED` once the publisher's session is closed. A refusal writes
/// nothing.
///
/// # Safety
/// `publisher` must be null or a live loaned publisher; `out` null or a struct of `struct_size`
/// writable bytes.
#[no_mangle]
pub unsafe extern "C" fn zext_publisher_get_link_gate(
    publisher: *const crate::pubsub::z_loaned_publisher_t,
    out: *mut zext_link_gate_t,
) -> ZResult {
    crate::ffi::guarded(|| {
        // SAFETY: the caller's.
        unsafe { link_gate(crate::pubsub::publisher_filter(publisher), out) }
    })
}

/// The door over linked sessions of the simulated world: one that states the wait of its
/// publishers' gates in its document and listens, one that states none and dials it.
#[cfg(all(
    test,
    feature = "config-document",
    feature = "peer",
    feature = "config-policy",
    feature = "config-limits",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
mod tests {
    use core::ffi::{c_void, CStr};
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;
    use crate::link_sets::tests::sessions::{count_sample, is_null, key, state, Node, World};
    use crate::publication::{zext_declare_publisher, zext_publisher_options_t};
    use crate::pubsub::{z_owned_publisher_t, z_owned_subscriber_t};
    use crate::query::{
        z_declare_queryable, z_owned_queryable_t, z_queryable_drop, z_queryable_loan,
        z_queryable_move,
    };
    use crate::result::ZEXT_ERR_UNSUPPORTED;
    use crate::{
        z_bytes_copy_from_str, z_bytes_move, z_closure_query, z_closure_query_move,
        z_closure_sample, z_closure_sample_move, z_declare_subscriber, z_owned_bytes_t,
        z_owned_closure_query_t, z_owned_closure_sample_t, z_publisher_drop, z_publisher_loan,
        z_publisher_move, z_publisher_put, z_session_loan, z_subscriber_drop, z_subscriber_move,
    };

    /// A session of `world`, listening or dialling the listener, whose config's document states
    /// `document` before the room for the entities the tests hold.
    fn open(world: &Arc<World>, listen: bool, document: &'static CStr) -> Node {
        world.configure_next_open(move |config| {
            // SAFETY: the config of the world's next open, loaned mutably.
            unsafe {
                assert_eq!(
                    crate::config_policy::zext_config_apply_document(config, document.as_ptr()),
                    Z_OK
                );
                state(config, c"off");
            }
        });
        if listen {
            world.listening()
        } else {
            world.dialling()
        }
    }

    /// A queryable on `text` of `session` whose closure calls nothing.
    ///
    /// # Safety
    /// `session` is a live open session.
    unsafe fn queryable(session: &Node, text: &'static str) -> z_owned_queryable_t {
        let mut closure: z_owned_closure_query_t = core::mem::zeroed();
        assert_eq!(
            z_closure_query(&mut closure, None, None, core::ptr::null_mut()),
            Z_OK
        );
        let mut queryable: z_owned_queryable_t = core::mem::zeroed();
        assert_eq!(
            z_declare_queryable(
                z_session_loan(&**session),
                &mut queryable,
                &key(text),
                z_closure_query_move(&mut closure),
                core::ptr::null(),
            ),
            Z_OK
        );
        queryable
    }

    /// Declare a publisher on `text` of `session` gated by `history` (null for none), answering
    /// the door's code and the block it wrote.
    ///
    /// # Safety
    /// `session` is a live open session; `history` null or a live loaned queryable.
    unsafe fn publisher(
        session: &Node,
        text: &'static str,
        history: *const c_void,
    ) -> (ZResult, z_owned_publisher_t) {
        let mut publisher: z_owned_publisher_t = core::mem::zeroed();
        let code = zext_declare_publisher(
            z_session_loan(&**session),
            &mut publisher,
            &key(text),
            core::ptr::null(),
            &zext_publisher_options_t {
                history_gate: history,
                ..zext_publisher_options_t::default()
            },
        );
        (code, publisher)
    }

    /// What `zext_publisher_get_link_gate` writes of `publisher`.
    ///
    /// # Safety
    /// `publisher` is a live publisher.
    unsafe fn report(publisher: &z_owned_publisher_t) -> zext_link_gate_t {
        let mut out = zext_link_gate_t {
            struct_size: core::mem::size_of::<zext_link_gate_t>(),
            reserved_size: [0; 8 - core::mem::size_of::<usize>()],
            held_back: u64::MAX,
            gated: false,
            history_gone: true,
            reserved_tail: [0xA5; 6],
        };
        assert_eq!(
            zext_publisher_get_link_gate(z_publisher_loan(publisher), &mut out),
            Z_OK
        );
        out
    }

    /// A publisher gated by its session's history queryable drops a put on a link whose gate is
    /// closed and counts it, while the dialler's subscriber hears nothing; once that queryable is
    /// undeclared before the publisher the report says so. A publisher with no gate reports none;
    /// a gate of another session's queryable is `Z_EINVAL` and one on a session whose config states
    /// no wait `ZEXT_ERR_UNSUPPORTED`, each leaving the publisher null; a null `out` and one short
    /// of the struct are refused. The CONTROL is the publisher with no gate on the same session.
    /// Turned red by a door that drops `history_gate` (`declared_on`), a gate handed to no
    /// engine (`gate`), a gate named across sessions (`history_on`), or a report that reads
    /// another filter's count.
    #[test]
    fn a_gated_publisher_holds_back_its_puts_and_reports_its_history_gone() {
        let world = World::new();
        // SAFETY: every pointer is to a live value of this frame; each owned block starts null
        // and is let go of once.
        unsafe {
            let listener = open(
                &world,
                true,
                c"{ zext: { \"publisher-link-gate-ms\": 600000 } }",
            );
            let dialler = open(&world, false, c"{ }");
            let mut history = queryable(&listener, "demo/gate/history");
            let mut elsewhere = queryable(&dialler, "demo/gate/history");

            let (code, refused) = publisher(
                &listener,
                "demo/gate/held",
                z_queryable_loan(&elsewhere).cast(),
            );
            assert_eq!(code, Z_EINVAL, "another session's queryable");
            assert!(is_null(&refused));
            let (code, refused) = publisher(
                &dialler,
                "demo/gate/held",
                z_queryable_loan(&elsewhere).cast(),
            );
            assert_eq!(code, ZEXT_ERR_UNSUPPORTED, "a session that states no wait");
            assert!(is_null(&refused));

            let heard = AtomicUsize::new(0);
            let mut closure: z_owned_closure_sample_t = core::mem::zeroed();
            assert_eq!(
                z_closure_sample(
                    &mut closure,
                    Some(count_sample),
                    None,
                    core::ptr::from_ref(&heard).cast_mut().cast(),
                ),
                Z_OK
            );
            let mut subscriber: z_owned_subscriber_t = core::mem::zeroed();
            assert_eq!(
                z_declare_subscriber(
                    z_session_loan(&*dialler),
                    &mut subscriber,
                    &key("demo/gate/held"),
                    z_closure_sample_move(&mut closure),
                    core::ptr::null(),
                ),
                Z_OK
            );
            let (code, mut gated) = publisher(
                &listener,
                "demo/gate/held",
                z_queryable_loan(&history).cast(),
            );
            assert_eq!(code, Z_OK);
            let (code, mut plain) = publisher(&listener, "demo/gate/plain", core::ptr::null());
            assert_eq!(code, Z_OK);
            let fresh = report(&gated);
            assert!(fresh.gated && !fresh.history_gone);
            assert_eq!(fresh.held_back, 0);
            let none = report(&plain);
            assert!(!none.gated && !none.history_gone, "CONTROL: no gate");
            assert_eq!(none.held_back, 0);

            world.turns_until("a put of the gated publisher to be held back", || {
                let mut payload: z_owned_bytes_t = core::mem::zeroed();
                assert_eq!(z_bytes_copy_from_str(&mut payload, c"x".as_ptr()), Z_OK);
                assert_eq!(
                    z_publisher_put(
                        z_publisher_loan(&gated),
                        z_bytes_move(&mut payload),
                        core::ptr::null(),
                    ),
                    Z_OK
                );
                report(&gated).held_back > 0
            });
            assert_eq!(
                heard.load(Ordering::SeqCst),
                0,
                "the closed link carried none"
            );

            let held = report(&gated).held_back;
            z_queryable_drop(z_queryable_move(&mut history));
            let gone = report(&gated);
            assert!(gone.gated && gone.history_gone, "the history went first");
            assert_eq!(gone.held_back, held, "what it held back stands");

            assert_eq!(
                zext_publisher_get_link_gate(z_publisher_loan(&gated), core::ptr::null_mut()),
                Z_ERR_NULL
            );
            let mut short = zext_link_gate_t {
                struct_size: core::mem::size_of::<usize>(),
                ..gone
            };
            assert_eq!(
                zext_publisher_get_link_gate(z_publisher_loan(&gated), &mut short),
                Z_EINVAL
            );
            assert_eq!(
                zext_publisher_get_link_gate(core::ptr::null(), &mut short),
                Z_EINVAL,
                "the struct is judged first"
            );

            z_publisher_drop(z_publisher_move(&mut gated));
            z_publisher_drop(z_publisher_move(&mut plain));
            z_subscriber_drop(z_subscriber_move(&mut subscriber));
            z_queryable_drop(z_queryable_move(&mut elsewhere));
            world.end([dialler, listener]);
        }
    }
}
