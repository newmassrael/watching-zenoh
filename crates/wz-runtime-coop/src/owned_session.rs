// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose link one owner holds (the drive loop's spawn over a closed set): the link's
//! sink is its owner (`CellOwner`), the session's pump reads it through a reference that counts
//! nothing (`OwnedLink`), and the session's actions send through a gate kept beside them in their
//! own cell (`GatedActions`), which every handle on the actions outlives the link by. The task the
//! session runs as holds the owner and lets the link go as it ends, the gate retired first
//! (`RowCell`), so a send through an actions handle the program kept past the session finds no
//! link and answers that its writer went. Nothing on the link is counted.
//!
//! The counted form is `session_drive::spawn_session` over an open set, whose actions and pump
//! share the link's cell by counted handles.

use core::future::Future;
use core::mem::MaybeUninit;
use core::pin::Pin;
use core::ptr::{addr_of_mut, NonNull};
use core::task::{Context, Poll};

use wz_session_core::driver_loop::{DriverOutcome, IterationEvent};
use wz_session_core::link::{BoxedLinkDriver, HeapRefused, ShareValues};
use wz_session_core::row_link::RowGate;
use wz_session_core::session_actions::SessionLinkActions;
use wz_session_core::session_init_params::SessionInitParams;

use crate::ip_link::OwnedLink;
use crate::link_cells::{CellRc, HeapCells, HeapHalves};
use crate::session_drive::{
    OpenedLink, OwnedHandles, SessionDatagramLink, SessionDriveConfig, SessionPump,
};
use crate::session_runtime::{CoopActions, CoopPlace, EntropyOf, RowCell, SessionHandle};
use crate::sync::LockKind;
use crate::{yield_now, ClockSource, CoopLocalJoinHandle, CoopLocalSet, CoopRuntime, CoopTime};

/// A session's actions and the gate every send of them resolves the session's link through, in
/// one cell ([`owned_actions`]): the gate lies as long as the last handle on the actions, so a
/// send made after the link's owner let it go finds the gate retired. Dropped in the order
/// declared, the actions first, then the gate, which nothing reads after.
pub struct GatedActions<C: ClockSource + 'static, D: BoxedLinkDriver + 'static, K: LockKind> {
    actions: SessionLinkActions<CoopRuntime<C, D, K>, CoopTime<C>>,
    gate: RowGate<K::Word>,
}

/// The hold of a session's link its owner keeps (`spawn_owned_session`): the link's one owner,
/// with the handle of the actions' gate on it, whose drop retires the gate before the link goes.
pub type OwnedLinkHold<D, K> =
    RowCell<D, <K as LockKind>::LinkCount, <K as LockKind>::Word, OwnedHandles>;

/// What a session's task keeps of its link ([`spawn_owned_session`]): the reference its pump
/// reads the link through, and the link's hold, which lets the link go after the pump.
pub struct OwnedLinkParts<D: BoxedLinkDriver + 'static, K: LockKind> {
    pump: OwnedLink<D, K::LinkCount>,
    held: OwnedLinkHold<D, K>,
}

/// The actions of a session over `opened`, a link of a closed set its sink owns, opened with
/// `params` on `clock`, built in one cell of the heap with the gate they send through, and what
/// the session's task keeps of the link ([`OwnedLinkParts`]). [`HeapRefused`] when the heap has no
/// room for the cell or the actions' halves, the link let go of.
pub fn owned_actions<C, D, K>(
    opened: OpenedLink<OwnedLink<D, K::LinkCount>, K::LinkCount>,
    params: SessionInitParams,
    clock: CoopTime<C>,
) -> Result<(SessionHandle<C, D, K>, OwnedLinkParts<D, K>), HeapRefused>
where
    C: ClockSource + 'static,
    D: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: LockKind,
    // The bound of the runtime's `ShareValues` impl, and not `CoopRuntime<C, D, K>: ShareValues`:
    // a bound on the runtime would stand for its `SessionRuntime` impl too and leave the
    // runtime's associated types (`LinkPlace`, `ActionsHandle`) unresolved here.
    K::Halves: HeapHalves,
{
    let OpenedLink { sink, pump } = opened;
    let claim =
        CellRc::<GatedActions<C, D, K>, K::LinkCount>::claim_of(&HeapCells).ok_or(HeapRefused)?;
    // SAFETY: on `Ok` both fields are written whole: the gate first, where it stays, then the
    // actions over a place on it. On `Err` only the gate was written, a word with no drop owed.
    let (whole, row) = unsafe {
        claim.try_made(|place: &mut MaybeUninit<GatedActions<C, D, K>>| {
            let at = place.as_mut_ptr();
            let gate = addr_of_mut!((*at).gate);
            gate.write(RowGate::empty());
            // SAFETY: the gate lies in the cell, which stays where it lies longer than the link
            // it gates: the link's hold retires the gate before the owner lets the link go.
            let row = (*gate).place(NonNull::from(&*sink));
            let actions =
                SessionLinkActions::build_placed(CoopPlace::Row(row), params, clock, |halves| {
                    let (link, kernel) = halves.into_values();
                    Ok::<_, HeapRefused>((
                        <CoopRuntime<C, D, K> as ShareValues>::share(link)?,
                        <CoopRuntime<C, D, K> as ShareValues>::share(kernel)?,
                    ))
                })?;
            addr_of_mut!((*at).actions).write(actions);
            Ok::<_, HeapRefused>(row)
        })?
    };
    // SAFETY: the actions are a field of the cell's value, which lives as long as the value does.
    let actions = unsafe {
        whole.part(|value| NonNull::new_unchecked(addr_of_mut!((*value.as_ptr()).actions)))
    };
    let held = RowCell::new(row, sink);
    Ok((CoopActions::Cell(actions), OwnedLinkParts { pump, held }))
}

/// The task a session whose link one owner holds runs as ([`spawn_owned_session`]): the session's
/// steps, then the hold of its link. Dropped in the order declared, whether the session ended or
/// the task was dropped before: the session, which reads the link through its pump, first, then
/// the hold, which retires the gate and lets the link go.
struct OwnedTask<S, D: BoxedLinkDriver + 'static, K: LockKind> {
    session: S,
    held: OwnedLinkHold<D, K>,
}

impl<S: Future, D: BoxedLinkDriver + 'static, K: LockKind> Future for OwnedTask<S, D, K> {
    type Output = S::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<S::Output> {
        // SAFETY: the session is pinned where the task is, never moved out of it, and the hold
        // beside it is not pinned (it is only dropped).
        unsafe { self.map_unchecked_mut(|task| &mut task.session) }.poll(cx)
    }
}

/// The steps of the session over `link`, as `session_drive::session_task` makes them, for a
/// session of any driver and lock kind.
async fn owned_session_steps<C, L, D, K, F>(
    runtime: CoopRuntime<C, D, K>,
    link: L,
    actions: SessionHandle<C, D, K>,
    entropy: EntropyOf<C, D, K>,
    clock: CoopTime<C>,
    config: SessionDriveConfig,
    mut on_event: F,
) -> DriverOutcome
where
    C: ClockSource,
    L: SessionDatagramLink,
    D: BoxedLinkDriver + 'static,
    K: LockKind,
    F: FnMut(IterationEvent<'_, '_>),
{
    let Some(mut pump) = SessionPump::try_new(runtime, link, actions, entropy, clock, config)
    else {
        return DriverOutcome::Refused;
    };
    loop {
        if let Some(outcome) = pump.step(&mut on_event) {
            return outcome;
        }
        yield_now().await;
    }
}

/// Spawn the session over `link`, the parts of a link [`owned_actions`] made with `actions`, onto
/// `local`: the task holds the link's hold and lets the link go as it ends, after the session's
/// pump. A handle on the actions the program keeps past the session sends nothing, the gate
/// retired. The form of `session_drive::spawn_session` for a closed set whose links are owned.
pub fn spawn_owned_session<C, D, K, F>(
    local: &CoopLocalSet<C>,
    link: OwnedLinkParts<D, K>,
    actions: SessionHandle<C, D, K>,
    entropy: EntropyOf<C, D, K>,
    clock: CoopTime<C>,
    config: SessionDriveConfig,
    on_event: F,
) -> CoopLocalJoinHandle<DriverOutcome>
where
    C: ClockSource + 'static,
    D: SessionDatagramLink + BoxedLinkDriver + 'static,
    K: LockKind,
    F: FnMut(IterationEvent<'_, '_>) + 'static,
{
    let runtime: CoopRuntime<C, D, K> = local.runtime().retyped();
    let OwnedLinkParts { pump, held } = link;
    local.spawn_local(OwnedTask {
        session: owned_session_steps(runtime, pump, actions, entropy, clock, config, on_event),
        held,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::rc::Rc;
    use alloc::vec;
    use core::cell::Cell;
    use wz_session_core::link::{LinkSendOutcome, LostCause, RxFrame};
    use wz_session_core::reliability::Reliability;
    use wz_session_core::signing_key::SigningKey;

    use crate::link_cells::{CellRef, OneTask};

    #[derive(Clone, Copy)]
    struct Stopped;
    impl ClockSource for Stopped {
        fn now_us(&self) -> u64 {
            1_000_000
        }
    }

    /// A link that counts its drops and carries nothing.
    struct Dropping(Rc<Cell<u32>>);

    impl Drop for Dropping {
        fn drop(&mut self) {
            self.0.set(self.0.get().saturating_add(1));
        }
    }

    impl SessionDatagramLink for Dropping {
        fn service(&self) {}
        fn service_within(&self, _max_wait_ms: u64) {}
        fn uses_wake_budget(&self) -> bool {
            false
        }
        fn try_recv(&self) -> Option<RxFrame> {
            None
        }
        fn lost(&self) -> Option<LostCause> {
            None
        }
        fn take_rx_dropped(&self) -> usize {
            0
        }
    }

    impl BoxedLinkDriver for Dropping {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close_blocking(&self) {}
    }

    fn params() -> SessionInitParams {
        SessionInitParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: [0x0A, 0x0B, 0x0C, 0x0D].into(),
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
            initial_sn: 0,
            cookie: vec![0u8; 16],
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            policy: wz_session_core::policy::SessionPolicy::defaults(),
            limits: wz_session_core::limits::SessionLimits::BUILD,
            cookie_signing_key: SigningKey::new(vec![7u8; 32])
                .expect(">=32-byte key")
                .into(),
            region: None,
        }
    }

    /// A session's actions over a link its sink owns send through the gate beside them to the
    /// link the pump reads; the link goes once, with its hold, in the order a task lets it go
    /// (the pump's reference first), and the actions, which outlive it, send through it no more.
    /// Turned red by a hold that leaves the gate live or the link kept, by actions that reach the
    /// link by a handle of their own, or by a reference that lets the link go.
    #[test]
    fn an_owned_link_goes_once_with_its_hold_and_its_actions_reach_it_no_more() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let opened = crate::ip_link::owned_opened(whole);
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, link) =
            owned_actions::<Stopped, Dropping, crate::sync::Shared>(opened, params(), clock)
                .expect("the heap has room");
        let reaches = |actions: &SessionHandle<Stopped, Dropping, crate::sync::Shared>| {
            actions.link.tx.place().resolve().is_some()
        };
        assert!(
            reaches(&actions),
            "CONTROL: the actions reach the link through the gate"
        );
        // The pump's reference goes with the rest of the parts at the block's end, the hold kept.
        let held = {
            let OwnedLinkParts { pump, held } = link;
            assert!(
                core::ptr::eq(CellRef::as_ptr(&pump.reference()), held.link()),
                "the pump reads the link the hold owns"
            );
            held
        };
        assert_eq!(drops.get(), 0, "the pump's reference lets nothing go");
        drop(held);
        assert_eq!(drops.get(), 1, "the hold let the link go, once");
        assert!(
            !reaches(&actions),
            "the actions outlive the link and reach it no more"
        );
        drop(actions);
        assert_eq!(drops.get(), 1, "the actions let nothing of the link go");
    }

    /// A stack's own link is owned only as the one handle on its cell (`ip_link::owned_link`): a
    /// handle a second one shares is handed back, and taken once that one is gone, its sink then
    /// the one that lets the link go. Turned red by an owner made of a shared cell, or by a pump
    /// that holds the link.
    #[test]
    fn a_link_is_owned_only_as_the_one_handle_on_its_cell() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let second = whole.clone();
        let Err(whole) = crate::ip_link::owned_link(whole) else {
            panic!("a cell two handles share is no one's to own");
        };
        drop(second);
        assert_eq!(
            drops.get(),
            0,
            "the handle handed back still holds the link"
        );
        // The pump, a reference, goes with the rest of the opened link here.
        let Ok(OpenedLink { sink, .. }) = crate::ip_link::owned_link(whole) else {
            panic!("the one handle on its cell is its owner's");
        };
        assert_eq!(drops.get(), 0, "the pump's reference lets nothing go");
        drop(sink);
        assert_eq!(drops.get(), 1, "the sink lets the link go, once");
    }
}
