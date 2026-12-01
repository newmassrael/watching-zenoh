// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose link one owner holds (the drive loop's spawn of a session that owns its link): the link's
//! sink is its owner (`CellOwner`), the session's pump reads it through a reference that counts
//! nothing (`OwnedLink`), and the session's actions send through a gate kept beside them in their
//! own cell (`GatedActions`), which every handle on the actions outlives the link by. The
//! session's pump (`OwnedPump`, stepped by its caller or by the task `spawn_owned_session`
//! makes) holds the owner and lets the link go after the pump, the gate retired first
//! (`RowCell`), so a send through an actions handle the program kept past the session finds no
//! link and answers that its writer went. Nothing on the link is counted. A holder that reads the
//! link otherwise, or sends through it alone, takes the actions and the hold alone
//! (`held_actions`).

use core::mem::MaybeUninit;
use core::ptr::{addr_of_mut, NonNull};

use wz_session_core::driver_loop::{DriverOutcome, EventSink, IterationEvent};
use wz_session_core::link::{BoxedLinkDriver, HeapRefused, ShareValues};
use wz_session_core::row_link::{RowGate, RowPlace};
use wz_session_core::session_actions::SessionLinkActions;
use wz_session_core::session_init_params::SessionInitParams;

use crate::ip_link::OwnedLink;
use crate::link_cells::{CellOwner, CellRc, CellRef, HeapCells, HeapHalves};
use crate::session_drive::{
    DefaultRouter, DynSink, HeldLink, OpenedLink, RxPathCounts, SessionDatagramLink,
    SessionDriveConfig, SessionLinks, SessionPump, SharedPump,
};
use crate::session_runtime::{CoopActions, EntropyOf, GatedHold, RowCell, SessionHandle};
use crate::sync::LockKind;
use crate::{yield_now, ClockSource, CoopLocalJoinHandle, CoopLocalSet, CoopRuntime, CoopTime};

/// A session's actions and the gate every send of them resolves the session's link through, in
/// one cell ([`owned_actions`]): the gate lies as long as the last handle on the actions, so a
/// send made after the link's owner let it go finds the gate retired. Dropped in the order
/// declared, the actions first, then the gate, which nothing reads after.
pub struct GatedActions<C: ClockSource + 'static, D: ?Sized + DynSink, K: LockKind> {
    actions: SessionLinkActions<CoopRuntime<C, D, K>, CoopTime<C>>,
    gate: RowGate<K::Word>,
    /// The actions hold a place on `gate`, a field of this same value, and resolve it while they
    /// drop (`LinkTx`'s drop gives back the slots it lent): the value is written in its cell and
    /// never moved, and a borrow of it as a whole, its drop's, must not take the gate's word from
    /// that place.
    _pinned: core::marker::PhantomPinned,
}

/// The hold of a session's link its owner keeps (`spawn_owned_session`): the link's one owner,
/// with the place of the actions' gate on it, whose drop retires the gate before the link goes,
/// and a handle on the actions' cell, which keeps the gate where the retire finds it
/// ([`GatedHold`]).
pub type OwnedLinkHold<D, K> = GatedHold<D, <K as LockKind>::LinkCount, <K as LockKind>::Word>;

/// A stack whose links one owner holds, each sent through as the stack's own type: the closed sets
/// a session made with [`owned_actions`] and spawned with [`spawn_owned_session`] opens over.
/// What a node written once for every stack opens its links through.
pub trait OwnedSetLinks:
    SessionLinks<Pump: SharedPump<Sink: Sized + SessionDatagramLink + BoxedLinkDriver + 'static>>
{
}

impl<
        L: SessionLinks<
            Pump: SharedPump<Sink: Sized + SessionDatagramLink + BoxedLinkDriver + 'static>,
        >,
    > OwnedSetLinks for L
{
}

/// The type a session over the owned set `L` sends through: the stack's own link.
pub type OwnedSinkOf<L> = <<L as SessionLinks>::Pump as SharedPump>::Sink;

/// The pump a session over the owned set `L` reads its link through.
pub type OwnedPumpOf<L> = <L as SessionLinks>::Pump;

/// What a session's task keeps of its link ([`spawn_owned_session`]): the pump that reads the
/// link, the reference [`owned_actions`] made or what [`Self::wrap_pump`] put around it, and
/// the link's hold, which lets the link go after the pump.
pub struct OwnedLinkParts<
    D: ?Sized + DynSink,
    K: LockKind,
    L = OwnedLink<D, <K as LockKind>::LinkCount>,
> {
    pump: L,
    held: OwnedLinkHold<D, K>,
}

impl<D: ?Sized + DynSink, K: LockKind, L> OwnedLinkParts<D, K, L> {
    /// The parts with the pump read through what `wrap` makes of it (a gate that holds its
    /// input back): made of the pump by value, so the session reads the link its hold owns
    /// through it.
    pub fn wrap_pump<P>(self, wrap: impl FnOnce(L) -> P) -> OwnedLinkParts<D, K, P> {
        let Self { pump, held } = self;
        OwnedLinkParts {
            pump: wrap(pump),
            held,
        }
    }

    /// The pump the session will read the link through.
    pub fn pump(&self) -> &L {
        &self.pump
    }
}

/// A session whose link one owner holds, as [`owned_actions`] makes it: its actions, and what its
/// task keeps of the link.
pub type OwnedSession<C, D, K, P> = (SessionHandle<C, D, K>, OwnedLinkParts<D, K, P>);

/// A link placed in a row of its own, as [`row_placed`] places it: the place a transmit half keeps
/// on it, and the hold that owns the link.
pub type PlacedLink<D, K> = (RowPlace<D, <K as LockKind>::Word>, OwnedLinkHold<D, K>);

/// `owner`'s link placed in a row of its own: the place a transmit half keeps on it, and the hold
/// that owns the link and retires the row's gate before it lets the link go, the gate in a cell of
/// the heap the hold keeps. What a holder that makes a transmit half of its own over a link (a
/// group's) places the link with, as [`held_actions`] places a session's. `None`, the link let
/// go of, when the heap has no room for the gate's cell.
///
/// # Safety
///
/// The place counts nothing and its gate lies in a cell only the hold keeps, which the hold gives
/// back as it is dropped: every copy of the place is let go of, or never resolved nor retired
/// again, before the hold is dropped (a transmit half kept in a field declared before the hold's,
/// as `GroupTxCore` keeps it). A place read after the hold went reads a cell given back.
pub unsafe fn row_placed<D, K>(owner: CellOwner<D, K::LinkCount>) -> Option<PlacedLink<D, K>>
where
    D: ?Sized + DynSink,
    K: LockKind,
{
    let gate = CellRc::<RowGate<K::Word>, K::LinkCount>::try_on_heap(RowGate::empty())?;
    // SAFETY: the caller lets every copy of the place go before the hold, the one keeper of the
    // gate's cell besides it (this function's own contract).
    Some(unsafe { row_placed_on::<D, K>(owner, gate) })
}

/// [`row_placed`] on `gate`, a handle on a gate's cell made empty, which the hold keeps beside
/// any other handle the caller keeps on it.
///
/// # Safety
///
/// `gate` holds no link, and every copy of the answered place is let go of, or never resolved nor
/// retired again, once the last handle on `gate`'s cell is given back: the hold's, as it is
/// dropped, where the caller keeps none.
unsafe fn row_placed_on<D, K>(
    owner: CellOwner<D, K::LinkCount>,
    gate: CellRc<RowGate<K::Word>, K::LinkCount>,
) -> PlacedLink<D, K>
where
    D: ?Sized + DynSink,
    K: LockKind,
{
    // SAFETY: the gate lies in its cell, which stays while any copy of the place is read (the
    // caller's contract), and the link stays valid until the hold retires the gate, before the
    // owner lets the link go (`RowCell`'s drop).
    let row = unsafe { gate.place(NonNull::from(&*owner)) };
    // SAFETY: `gate` is a handle on the gate `row` was placed on.
    let hold = unsafe { GatedHold::new(RowCell::new(row, owner), Some(gate)) };
    (row, hold)
}

/// A link of the type `X` held by one owner of the sink type `D`, the type a session's walk sends
/// through, read as its own type: what a holder that makes a transmit half over a link it holds
/// beside a stack's (a group's driver) keeps as its typed handle on the link. Its drop retires the
/// link's row and lets the link go.
pub struct TypedHold<X: ?Sized, D: ?Sized + DynSink, K: LockKind> {
    typed: CellRef<X, K::LinkCount>,
    _hold: OwnedLinkHold<D, K>,
}

impl<X: ?Sized, D: ?Sized + DynSink, K: LockKind> core::ops::Deref for TypedHold<X, D, K> {
    type Target = X;

    fn deref(&self) -> &X {
        // The reference is read while the hold, the link's owner, stands: it is this value's.
        &self.typed
    }
}

/// A link held beside a stack's, placed in a row of its own ([`place_held`]): the place a transmit
/// half keeps on it, and the typed hold on it.
pub type PlacedTyped<X, D, K> = (RowPlace<D, <K as LockKind>::Word>, TypedHold<X, D, K>);

/// `held`, a link a sink type holds beside a stack's (`HoldsLink::hold`): its owner and a
/// reference on it as its own type, placed in a row of its own ([`row_placed`]), the place a
/// transmit half keeps on the link and the typed hold that owns it. `None`, the link let go of,
/// when the heap has no room for the row's gate.
///
/// # Safety
///
/// As for [`row_placed`]: every copy of the place is let go of, or never resolved nor retired
/// again, before the typed hold is dropped.
pub unsafe fn place_held<X, D, K>(
    held: HeldLink<D, X, K::LinkCount>,
) -> Option<PlacedTyped<X, D, K>>
where
    X: ?Sized,
    D: ?Sized + DynSink,
    K: LockKind,
{
    let (owner, typed) = held;
    // SAFETY: the caller's contract is `row_placed`'s, the typed hold being the hold.
    let (place, hold) = unsafe { row_placed::<D, K>(owner) }?;
    Some((place, TypedHold { typed, _hold: hold }))
}

/// A session whose link one owner holds, as [`held_actions`] makes it: its actions, and the link's
/// hold, which retires the gate they send through and lets the link go.
pub type HeldSession<C, D, K> = (SessionHandle<C, D, K>, OwnedLinkHold<D, K>);

/// The actions of a session that sends through `sink`, a link its one owner holds, opened with
/// `params` on `clock`, built in one cell of the heap with the gate they send through, and the
/// link's hold, which owns the link and retires the gate before it lets the link go: what
/// [`owned_actions`] makes beside a pump, for a holder that reads the link otherwise or sends
/// through it alone. [`HeapRefused`] when the heap has no room for the cell or the actions'
/// halves, the link let go of.
pub fn held_actions<C, D, K>(
    sink: CellOwner<D, K::LinkCount>,
    params: SessionInitParams,
    clock: CoopTime<C>,
) -> Result<HeldSession<C, D, K>, HeapRefused>
where
    C: ClockSource + 'static,
    D: ?Sized + DynSink,
    K: LockKind,
    // The bound of the runtime's `ShareValues` impl, as [`owned_actions`] states it.
    K::Halves: HeapHalves,
{
    let claim =
        CellRc::<GatedActions<C, D, K>, K::LinkCount>::claim_of(&HeapCells).ok_or(HeapRefused)?;
    // SAFETY: on `Ok` every field is written whole: the marker and the gate first, where the gate
    // stays, then the actions over a place on it. On `Err` only the marker and the gate were
    // written, neither owed a drop.
    let (whole, row) = unsafe {
        claim.try_made(|place: &mut MaybeUninit<GatedActions<C, D, K>>| {
            let at = place.as_mut_ptr();
            addr_of_mut!((*at)._pinned).write(core::marker::PhantomPinned);
            let gate = addr_of_mut!((*at).gate);
            gate.write(RowGate::empty());
            // SAFETY: the gate lies in the cell, which stays where it lies longer than the link
            // it gates: the link's hold retires the gate before the owner lets the link go.
            let row = (*gate).place(NonNull::from(&*sink));
            let actions = SessionLinkActions::build_placed(row, params, clock, |halves| {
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
    // SAFETY: the gate and the actions are fields of the cell's value, which live as long as the
    // value does.
    let (gate, actions) = unsafe {
        (
            whole
                .clone()
                .part(|value| NonNull::new_unchecked(addr_of_mut!((*value.as_ptr()).gate))),
            whole.part(|value| NonNull::new_unchecked(addr_of_mut!((*value.as_ptr()).actions))),
        )
    };
    // SAFETY: `gate` is a handle on the gate `row` was placed on.
    let held = unsafe { GatedHold::new(RowCell::new(row, sink), Some(gate)) };
    Ok((CoopActions::Cell(actions), held))
}

/// The actions of a session over `opened`, a link of a closed set its sink owns (sent through as
/// `D`, read through the pump `P`), opened with `params` on `clock`, built in one cell of the
/// heap with the gate they send through ([`held_actions`]), and what the session's task keeps of
/// the link ([`OwnedLinkParts`]). [`HeapRefused`] when the heap has no room for the cell or the
/// actions' halves, the link let go of.
pub fn owned_actions<C, D, K, P>(
    opened: OpenedLink<P, K::LinkCount>,
    params: SessionInitParams,
    clock: CoopTime<C>,
) -> Result<OwnedSession<C, D, K, P>, HeapRefused>
where
    C: ClockSource + 'static,
    D: ?Sized + DynSink,
    K: LockKind,
    P: SharedPump<K::LinkCount, Sink = D>,
    // The bound of the runtime's `ShareValues` impl, and not `CoopRuntime<C, D, K>: ShareValues`:
    // a bound on the runtime would stand for its `SessionRuntime` impl too and leave the
    // runtime's associated types (`LinkPlace`, `ActionsHandle`) unresolved here.
    K::Halves: HeapHalves,
{
    let OpenedLink { sink, pump } = opened;
    let (actions, held) = held_actions::<C, D, K>(sink, params, clock)?;
    Ok((actions, OwnedLinkParts { pump, held }))
}

/// A session whose link one owner holds, as a pump its caller steps: the session's pump, which
/// reads the link through a reference that counts nothing, and the link's hold, which retires the
/// actions' gate and lets the link go ([`OwnedLinkHold`]).
///
/// # Safety argument
///
/// The pump reads the link the hold owns, so nothing may read through it once the hold let the
/// link go. The two are made together ([`Self::try_new`]) and never handed out: the pump is only
/// stepped ([`Self::step`]), so it cannot be moved into another `OwnedPump` whose hold owns
/// another link. Dropped in the order declared, the pump first, then the hold, whether the session
/// ended or its caller let it go before. A debug build checks it besides: each read through the
/// pump's reference asserts the owner it was made from still lives (`CellRef`).
pub struct OwnedPump<C, D, K, L = OwnedLink<D, <K as LockKind>::LinkCount>>
where
    C: ClockSource,
    D: ?Sized + DynSink,
    K: LockKind,
    L: SessionDatagramLink,
{
    pump: SessionPump<C, L, D, DefaultRouter, K>,
    held: OwnedLinkHold<D, K>,
}

impl<C, D, K, L> OwnedPump<C, D, K, L>
where
    C: ClockSource,
    D: ?Sized + DynSink,
    K: LockKind,
    L: SessionDatagramLink,
{
    /// The session over `link`, the parts of a link [`owned_actions`] made with `actions`, as
    /// `SessionPump::try_new` builds it. `None` when the pump is refused room, the link let go
    /// of then, after the pump's reference.
    pub fn try_new(
        runtime: CoopRuntime<C, D, K>,
        link: OwnedLinkParts<D, K, L>,
        actions: SessionHandle<C, D, K>,
        entropy: EntropyOf<C, D, K>,
        clock: CoopTime<C>,
        config: SessionDriveConfig,
    ) -> Option<Self> {
        let OwnedLinkParts { pump, held } = link;
        let pump = SessionPump::try_new(runtime, pump, actions, entropy, clock, config)?;
        Some(Self { pump, held })
    }

    /// Advance the session by one iteration (`SessionPump::step`): `Some(outcome)` once it is
    /// finished.
    pub fn step<F: EventSink>(&mut self, on_event: &mut F) -> Option<DriverOutcome> {
        self.pump.step(on_event)
    }

    /// The runtime the session was built against, whose executor pass a synchronous driver takes
    /// between steps (`SessionPump::runtime`).
    pub fn runtime(&self) -> &CoopRuntime<C, D, K> {
        self.pump.runtime()
    }

    /// The units the session dispatched so far, by the path they took
    /// ([`SessionPump::rx_path_counts`]).
    pub fn rx_path_counts(&self) -> RxPathCounts {
        self.pump.rx_path_counts()
    }

    /// The session's reassembly Router ([`SessionPump::reassembly`]), and through it the arena
    /// and its table: what a caller reads to account the slots a delivered payload was staged in.
    #[cfg(all(feature = "reassembly", feature = "reassembly-slots"))]
    pub fn reassembly(&self) -> &crate::reassembly_rx::InPlaceReassembly {
        self.pump.reassembly()
    }

    /// The link, as its hold owns it: what the caller reads off the link while the session stands
    /// (its locators, a fault it kept), before the pump lets it go.
    pub fn link(&self) -> &D {
        self.held.link()
    }
}

/// The steps of the session over `link`, as `session_drive::session_task` makes them, for a
/// session of any driver and lock kind. The pump is built here, in the task, so a dialling
/// session speaks only once the task that steps it exists.
async fn owned_session_steps<C, D, K, L, F>(
    runtime: CoopRuntime<C, D, K>,
    link: OwnedLinkParts<D, K, L>,
    actions: SessionHandle<C, D, K>,
    entropy: EntropyOf<C, D, K>,
    clock: CoopTime<C>,
    config: SessionDriveConfig,
    mut on_event: F,
) -> DriverOutcome
where
    C: ClockSource,
    D: ?Sized + DynSink,
    K: LockKind,
    L: SessionDatagramLink,
    F: FnMut(IterationEvent<'_, '_>),
{
    let Some(mut pump) = OwnedPump::try_new(runtime, link, actions, entropy, clock, config) else {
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
/// retired.
pub fn spawn_owned_session<C, D, K, L, F>(
    local: &CoopLocalSet<C>,
    link: OwnedLinkParts<D, K, L>,
    actions: SessionHandle<C, D, K>,
    entropy: EntropyOf<C, D, K>,
    clock: CoopTime<C>,
    config: SessionDriveConfig,
    on_event: F,
) -> CoopLocalJoinHandle<DriverOutcome>
where
    C: ClockSource + 'static,
    D: ?Sized + DynSink,
    K: LockKind,
    L: SessionDatagramLink + 'static,
    F: FnMut(IterationEvent<'_, '_>) + 'static,
{
    let runtime: CoopRuntime<C, D, K> = local.runtime().retyped();
    local.spawn_local(owned_session_steps(
        runtime, link, actions, entropy, clock, config, on_event,
    ))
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
            owned_actions::<Stopped, Dropping, crate::sync::Shared, _>(opened, params(), clock)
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

    /// A source that answers sevens: the session draws its nonce from it and nothing here reads
    /// the value.
    struct Sevens;

    impl wz_session_core::entropy::EntropySource for Sevens {
        fn try_fill_bytes(
            &mut self,
            buf: &mut [u8],
        ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
            buf.fill(7);
            Ok(())
        }
    }

    /// An owned pump steps the session over the link its hold owns, and lets the link go once, as
    /// it is dropped; the actions kept past it reach the link no more. CONTROL: the actions reach
    /// the link while the pump stands. Turned red by a pump that lets the link go before it is
    /// dropped, or keeps it after.
    #[test]
    fn an_owned_pump_steps_its_session_and_lets_its_link_go_once_as_it_is_dropped() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, link) = owned_actions::<Stopped, Dropping, crate::sync::Shared, _>(
            crate::ip_link::owned_opened(whole),
            params(),
            clock.clone(),
        )
        .expect("the heap has room");
        let entropy =
            crate::session_runtime::SessionEntropy::try_new(Sevens).expect("the heap has room");
        let mut pump = OwnedPump::try_new(
            runtime.retyped(),
            link,
            actions.clone(),
            entropy,
            clock,
            SessionDriveConfig {
                timeouts: wz_session_core::session_timeouts::SessionTimeouts::from_build(),
                role: crate::session_drive::SessionRole::Acceptor,
                max_iters: Some(1),
            },
        )
        .expect("the heap has room");
        pump.runtime().run_until_idle();
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        assert!(
            actions.link.tx.place().resolve().is_some(),
            "CONTROL: the actions reach the link while the pump stands"
        );
        assert!(
            Rc::ptr_eq(&pump.link().0, &drops),
            "the pump's link is the link its hold owns"
        );
        assert_eq!(drops.get(), 0, "the link stands while its pump does");
        drop(pump);
        assert_eq!(drops.get(), 1, "the pump let the link go, once");
        assert!(
            actions.link.tx.place().resolve().is_none(),
            "the actions outlive the link and reach it no more"
        );
    }

    /// The hold outlives every handle on the actions and still retires their gate where it lies:
    /// its own handle on the actions' cell keeps the cell, which is given back only after the
    /// hold let the link go. A hold that kept no handle on the gate's cell would retire a gate in
    /// a cell given back here, which a run under a memory checker reports; turned red as it runs
    /// by a hold that lets the link go before it is dropped, or twice.
    #[test]
    fn a_hold_that_outlives_the_actions_retires_their_gate_and_lets_the_link_go_once() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let (actions, link) = owned_actions::<Stopped, Dropping, crate::sync::Shared, _>(
            crate::ip_link::owned_opened(whole),
            params(),
            CoopTime::new(&runtime),
        )
        .expect("the heap has room");
        let OwnedLinkParts { held, .. } = link;
        drop(actions);
        assert_eq!(drops.get(), 0, "the actions let nothing of the link go");
        drop(held);
        assert_eq!(drops.get(), 1, "the hold let the link go, once");
    }

    /// A link of an open set is owned behind its tables (`ip_link::owned_behind_tables`) only as
    /// the one handle on its cell: the pump reads it behind the table of the session's link, the
    /// sink sends through it behind the driver's and lets it go, once. Turned red by an owner made
    /// of a shared cell, or by a sink behind the table that lets the link go twice or not at all.
    #[test]
    fn an_open_link_is_owned_behind_tables_and_let_go_by_its_sink_once() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let second = whole.clone();
        let Err(whole) = crate::ip_link::owned_behind_tables(whole) else {
            panic!("a cell two handles share is no one's to own");
        };
        drop(second);
        let Ok(OpenedLink { sink, pump }) = crate::ip_link::owned_behind_tables(whole) else {
            panic!("the one handle on its cell is its owner's");
        };
        assert!(
            pump.try_recv().is_none(),
            "the pump reads the link behind its table"
        );
        assert!(matches!(
            sink.send_blocking(&[], Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        assert_eq!(drops.get(), 0, "the link stands while its sink does");
        drop(sink);
        assert_eq!(drops.get(), 1, "the sink lets the link go, once");
    }

    /// Actions over a sink one owner holds reach the link while its hold stands, and the hold lets
    /// the link go once, the actions reaching it no more after: the actions keep no link of their
    /// own. Turned red by actions that keep the link past the hold, or a hold that lets it go twice.
    #[test]
    fn actions_over_a_held_sink_reach_it_until_the_hold_lets_it_go() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let Ok(owner) = CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (actions, hold) =
            held_actions::<Stopped, Dropping, crate::sync::Shared>(owner, params(), clock)
                .expect("the heap has room");
        assert!(
            actions.link.tx.place().resolve().is_some(),
            "the actions reach the link while its hold stands"
        );
        assert_eq!(drops.get(), 0);
        drop(hold);
        assert_eq!(drops.get(), 1, "the hold lets the link go, once");
        assert!(
            actions.link.tx.place().resolve().is_none(),
            "and the actions reach it no more"
        );
        drop(actions);
        assert_eq!(drops.get(), 1, "the actions kept no link of their own");
    }

    /// A gate's cell made empty, for a test that keeps a handle on it beside the hold's
    /// (`row_placed_on`), so the place it reads after the hold went reads a cell still kept.
    fn test_gate() -> CellRc<RowGate<<crate::sync::Shared as LockKind>::Word>, OneTask> {
        CellRc::try_on_heap(RowGate::empty()).expect("the heap has room")
    }

    /// A link placed in a row of its own resolves through its place while its hold stands, and
    /// once the hold goes the place resolves to nothing, the link is let go of once and the hold
    /// gives back its handle on the gate's cell: the place counts nothing, so a place read past its
    /// hold with no other handle on the cell reads a cell given back (`row_placed`'s contract).
    /// The test keeps a handle of its own, so the read after the drop is of a cell it keeps.
    /// CONTROL: the cell has the test's and the hold's handles while the hold stands. Turned red by
    /// a place that resolves past its hold, a hold that keeps the gate's cell past its drop, or one
    /// that lets the link go twice or not at all.
    #[test]
    fn a_row_placed_link_resolves_until_its_hold_lets_it_go() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let Ok(owner) = CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        let gate = test_gate();
        // SAFETY: the test keeps `gate`, a handle on the gate's cell, past its every read of the
        // place.
        let (place, hold) =
            unsafe { row_placed_on::<Dropping, crate::sync::Shared>(owner, gate.clone()) };
        assert!(
            place.resolve().is_some(),
            "the place reaches the link its hold owns"
        );
        assert_eq!(
            CellRc::handles(&gate),
            2,
            "CONTROL: the hold keeps a handle on the gate's cell"
        );
        assert_eq!(drops.get(), 0);
        drop(hold);
        assert!(place.resolve().is_none(), "the hold retired the place");
        assert_eq!(drops.get(), 1, "and let the link go, once");
        assert_eq!(
            CellRc::handles(&gate),
            1,
            "and gave back its handle on the gate's cell"
        );
    }

    /// A link placed in a row of its own through `row_placed` resolves through its place while
    /// its hold stands, and the hold lets the link go once; no copy of the place is read after the
    /// hold went (`row_placed`'s contract). Turned red by a place that reaches no link while its
    /// hold stands, or a hold that lets the link go twice or not at all.
    #[test]
    fn a_row_placed_link_is_let_go_once_by_its_hold() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let Ok(owner) = CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        // SAFETY: the place is read only before the hold is dropped.
        let (place, hold) = unsafe { row_placed::<Dropping, crate::sync::Shared>(owner) }
            .expect("the heap has room");
        assert!(
            place.resolve().is_some(),
            "the place reaches the link its hold owns"
        );
        assert_eq!(drops.get(), 0);
        drop(hold);
        assert_eq!(drops.get(), 1, "the hold let the link go, once");
    }

    /// A link held beside a stack's and placed in a row of its own reads as its own type through
    /// the typed hold while the hold stands, the place reaching it too; the hold's drop retires the
    /// place, lets the link go once and gives back its handle on the gate's cell, which the test
    /// keeps a handle of its own on, so the read after the drop is of a cell it keeps (a place
    /// read past its hold with no other handle reads a cell given back: `place_held`'s contract).
    /// CONTROL: the cell has the test's and the hold's handles while the hold stands. Turned red by
    /// a typed hold that keeps the link or the gate's cell past its drop, or a place that reaches
    /// the link after.
    #[test]
    fn a_held_link_placed_in_a_row_reads_as_its_own_type_until_its_hold_goes() {
        use crate::session_drive::HoldsLink;

        let drops = Rc::new(Cell::new(0));
        let (owner, typed) =
            <dyn BoxedLinkDriver as HoldsLink<Dropping, OneTask>>::hold(Dropping(drops.clone()))
                .expect("the heap has room");
        let gate = test_gate();
        // SAFETY: the test keeps `gate`, a handle on the gate's cell, past its every read of the
        // place.
        let (place, hold) = unsafe {
            row_placed_on::<dyn BoxedLinkDriver, crate::sync::Shared>(owner, gate.clone())
        };
        let typed: TypedHold<Dropping, dyn BoxedLinkDriver, crate::sync::Shared> =
            TypedHold { typed, _hold: hold };
        assert!(
            typed.try_recv().is_none(),
            "the typed hold reads the link as its own type"
        );
        assert!(place.resolve().is_some(), "and the place reaches it");
        assert_eq!(
            CellRc::handles(&gate),
            2,
            "CONTROL: the hold keeps a handle on the gate's cell"
        );
        drop(typed);
        assert!(
            place.resolve().is_none(),
            "the hold's drop retired the place"
        );
        assert_eq!(drops.get(), 1, "and let the link go, once");
        assert_eq!(
            CellRc::handles(&gate),
            1,
            "and gave back its handle on the gate's cell"
        );
    }

    /// `place_held` answers a typed hold that reads the link as its own type and a place that
    /// reaches it while the hold stands; the hold lets the link go once, no copy of the place read
    /// after (`place_held`'s contract). Turned red by a typed hold of another link, or a hold that
    /// lets the link go twice or not at all.
    #[test]
    fn a_held_link_placed_by_place_held_is_let_go_once_by_its_typed_hold() {
        use crate::session_drive::HoldsLink;

        let drops = Rc::new(Cell::new(0));
        let held =
            <dyn BoxedLinkDriver as HoldsLink<Dropping, OneTask>>::hold(Dropping(drops.clone()))
                .expect("the heap has room");
        // SAFETY: the place is read only before the typed hold is dropped.
        let (place, typed) =
            unsafe { place_held::<Dropping, dyn BoxedLinkDriver, crate::sync::Shared>(held) }
                .expect("the heap has room");
        assert!(typed.try_recv().is_none(), "the typed hold reads the link");
        assert!(place.resolve().is_some(), "and the place reaches it");
        drop(typed);
        assert_eq!(drops.get(), 1, "the hold let the link go, once");
    }
}
