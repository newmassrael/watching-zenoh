// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session whose link one owner holds (the drive loop's spawn of a session that owns its link): the link's
//! sink is its owner (`CellOwner`), the session's pump reads it through a reference that counts
//! nothing (`OwnedLink`), and the session's actions send through a gate kept beside them in their
//! own cell (`GatedActions`), which the link's hold owns and lets go of last
//! (`ActionsOwner`). The session's own parts (its pump, its binding, its records) reach the actions
//! by references that count nothing; the program reads them through a key into its runtime's table
//! of gates (`crate::held_gates`), which answers nothing once the hold let the actions go, so a
//! session ended is read as gone and nothing keeps its actions. The session's pump (`OwnedPump`,
//! stepped by its caller or by the task `spawn_owned_session` makes) holds the hold and lets the
//! link go after the pump, the gate retired first (`FaceLinkCell`). Nothing on the link or the actions
//! is counted. A holder that reads the link otherwise, or sends through it alone, takes the actions
//! and the hold alone (`held_actions`).

use core::ptr::NonNull;

use wz_session_core::link::BoxedLinkDriver;
use wz_session_core::row_link::RowPlace;

use crate::gates::{GateWord, GatesRef};
use crate::link_cells::{CellOwner, CellRef};
use crate::session_drive::{DynSink, HeldLink, SessionDatagramLink, SessionLinks, SharedPump};
use crate::session_runtime::{FaceLinkCell, GatedHold};
use crate::sync::LockKind;

#[cfg(feature = "held-sessions")]
use {
    crate::held_gates::{ClaimRefused, GatesFull, Owed, SessionKey},
    crate::ip_link::OwnedLink,
    crate::link_cells::{release_owned, CellRc, HeapCells, HeapHalves},
    crate::session_drive::{DefaultRouter, OpenedLink, SessionDriveConfig, SessionPump},
    crate::session_runtime::{CoopActions, EntropyOf, SessionHandle},
    crate::{yield_now, ClockSource, CoopLocalJoinHandle, CoopLocalSet, CoopRuntime, CoopTime},
    core::mem::MaybeUninit,
    core::ptr::addr_of_mut,
    wz_session_core::driver_loop::{DriverOutcome, EventSink, IterationEvent},
    wz_session_core::link::HeapRefused,
    wz_session_core::session_actions::SessionLinkActions,
    wz_session_core::session_init_params::SessionInitParams,
    wz_session_core::unicast_rx::UnicastRx,
};

/// A session's actions and a count on the gate table every send of them resolves the session's
/// link through ([`owned_actions`]): the runtime's ([`crate::gates`]), whose gates never move nor
/// go back to their first generation, so a send made after the link's owner let it go finds its
/// gate retired. The gate lies in that table and not in this value: the actions' link holds a place
/// on it, which its drop still reads (`LinkTx`'s), and the drop of this value takes the value by a
/// unique borrow, under which no place into it may be read. The count keeps the table past the
/// actions' drop, as the hold's keeps it past the hold's.
#[cfg(feature = "held-sessions")]
pub struct GatedActions<C: ClockSource + 'static, D: ?Sized + DynSink, K: LockKind> {
    actions: SessionLinkActions<CoopRuntime<C, D, K>, CoopTime<C>>,
    _gates: GatesRef,
}

/// The hold of a link one owner holds in a row of its own (`row_placed`): the link's one owner,
/// with the place of the row's gate on it, whose drop retires the gate before the link goes, and a
/// handle on the gate's cell, which keeps the gate where the retire finds it ([`GatedHold`]).
pub type OwnedLinkHold<D, K> = GatedHold<D, <K as LockKind>::LinkCount, <K as LockKind>::Word>;

/// The actions of a session whose link one owner holds, as their type.
#[cfg(feature = "held-sessions")]
pub type HeldActionsOf<C, D, K> = SessionLinkActions<CoopRuntime<C, D, K>, CoopTime<C>>;

/// The key a program reads a session whose link one owner holds through
/// ([`CoopRuntime::held`]): the session's slot in its runtime's table of gates.
#[cfg(feature = "held-sessions")]
pub type HeldKey<C, D, K> = SessionKey<HeldActionsOf<C, D, K>>;

/// Why a session whose link one owner holds was not made: the heap had no room for its parts, or
/// its runtime holds the gates of as many sessions as it may, its configured tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "held-sessions")]
pub enum HeldRefused {
    /// The heap had no room for the session's parts.
    Heap,
    /// The runtime's table of gates is full at its bound.
    Gates(GatesFull),
}

#[cfg(feature = "held-sessions")]
impl From<HeapRefused> for HeldRefused {
    fn from(_: HeapRefused) -> Self {
        Self::Heap
    }
}

/// The owner of a held session's actions and their gate, and the session's slot in its runtime's
/// table of gates: the last part of the link's hold ([`SessionLinkHold`]), dropped after the link
/// went. Its drop retires the slot, so a program's key reads nothing from here, and lets the actions
/// go, or leaves their drop to a read under way, which runs it as it leaves.
#[cfg(feature = "held-sessions")]
pub struct ActionsOwner<C: ClockSource, D: ?Sized + DynSink, K: LockKind> {
    /// The cell of the actions and their gate, as its owner's head ([`CellOwner::into_head`]).
    head: *mut (),
    key: HeldKey<C, D, K>,
    /// What reaches the runtime's table of gates.
    time: CoopTime<C>,
}

#[cfg(feature = "held-sessions")]
impl<C: ClockSource, D: ?Sized + DynSink, K: LockKind> Drop for ActionsOwner<C, D, K> {
    fn drop(&mut self) {
        let owed = Owed {
            drop: release_owned::<K::LinkCount>,
            at: self.head,
        };
        if self
            .time
            .gates()
            .retire(self.key.at(), self.key.generation(), owed)
        {
            // SAFETY: no read holds the actions, and the owner's head is let go of here once.
            unsafe { release_owned::<K::LinkCount>(self.head) };
        }
    }
}

/// The hold of a session's link its owner keeps (`spawn_owned_session`): the link's one owner,
/// with the place of the actions' gate on it, whose drop retires the gate before the link goes,
/// then the owner of the actions and that gate ([`ActionsOwner`]).
#[cfg(feature = "held-sessions")]
pub type SessionLinkHold<C, D, K> =
    GatedHold<D, <K as LockKind>::LinkCount, <K as LockKind>::Word, ActionsOwner<C, D, K>>;

/// A stack whose links one owner holds, each sent through as the stack's own type: the closed sets
/// a session made with `owned_actions` and spawned with `spawn_owned_session` opens over.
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
#[cfg(feature = "held-sessions")]
pub struct OwnedLinkParts<
    C: ClockSource,
    D: ?Sized + DynSink,
    K: LockKind,
    L = OwnedLink<D, <K as LockKind>::LinkCount>,
> {
    pump: L,
    /// The session's actions, read by references that count nothing while the hold owns them.
    actions: SessionHandle<C, D, K>,
    held: SessionLinkHold<C, D, K>,
}

#[cfg(feature = "held-sessions")]
impl<C: ClockSource, D: ?Sized + DynSink, K: LockKind, L> OwnedLinkParts<C, D, K, L> {
    /// The parts with the pump read through what `wrap` makes of it (a gate that holds its
    /// input back): made of the pump by value, so the session reads the link its hold owns
    /// through it.
    pub fn wrap_pump<P>(self, wrap: impl FnOnce(L) -> P) -> OwnedLinkParts<C, D, K, P> {
        let Self {
            pump,
            actions,
            held,
        } = self;
        OwnedLinkParts {
            pump: wrap(pump),
            actions,
            held,
        }
    }

    /// The session's actions, for a part of the session the parts are handed to (a gate the pump
    /// is wrapped in), read while the parts stand.
    pub fn actions(&self) -> &SessionHandle<C, D, K> {
        &self.actions
    }

    /// The pump the session will read the link through.
    pub fn pump(&self) -> &L {
        &self.pump
    }
}

/// A session whose link one owner holds, as [`owned_actions`] makes it: its actions, and what its
/// task keeps of the link.
#[cfg(feature = "held-sessions")]
pub type OwnedSession<C, D, K, P> = (HeldKey<C, D, K>, OwnedLinkParts<C, D, K, P>);

/// A link placed in a row of its own, as [`row_placed`] places it: the place a transmit half keeps
/// on it, and the hold that owns the link.
pub type PlacedLink<D, K> = (RowPlace<D, <K as LockKind>::Word>, OwnedLinkHold<D, K>);

/// `owner`'s link placed on a gate of `gates`, the table its holder keeps: the place a transmit half keeps
/// on it, and the hold that owns the link, retires the gate before it lets the link go and keeps a
/// count on the table. What a holder that makes a transmit half of its own over a link (a group's)
/// places the link with, as `held_actions` places a session's. `None`, the link let go of, when
/// the heap has no room for another chunk of the table.
///
/// # Safety
///
/// The place counts nothing: every copy of it is let go of, or never resolved nor retired again,
/// before the last count on the table goes, which the hold keeps one of.
pub unsafe fn row_placed<D, K>(
    owner: CellOwner<D, K::LinkCount>,
    gates: &GatesRef,
) -> Option<PlacedLink<D, K>>
where
    D: ?Sized + DynSink,
    K: LockKind,
    K::Word: GateWord,
{
    // SAFETY: the table's gates outlive every place on them (this function's contract, the hold's
    // count among the counts on it), and the link stays valid until the hold retires the gate,
    // before the owner lets the link go (`FaceLinkCell`'s drop).
    let row = unsafe { gates.place::<K::Word, D>(NonNull::from(&*owner)) }?;
    // SAFETY: `gates` is the table `row`'s gate lies in.
    let hold = unsafe { GatedHold::new(FaceLinkCell::new(row, owner), Some(gates.clone())) };
    Some((row, hold))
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
    gates: &GatesRef,
) -> Option<PlacedTyped<X, D, K>>
where
    X: ?Sized,
    D: ?Sized + DynSink,
    K: LockKind,
    K::Word: GateWord,
{
    let (owner, typed) = held;
    // SAFETY: the caller's contract is `row_placed`'s, the typed hold being the hold.
    let (place, hold) = unsafe { row_placed::<D, K>(owner, gates) }?;
    Some((place, TypedHold { typed, _hold: hold }))
}

/// A session whose link one owner holds, as [`held_actions`] makes it: the handle its own parts
/// read its actions by, the link's hold, which owns the link and the actions, and the key a
/// program reads the session through.
#[cfg(feature = "held-sessions")]
pub type HeldParts<C, D, K> = (
    SessionHandle<C, D, K>,
    SessionLinkHold<C, D, K>,
    HeldKey<C, D, K>,
);

/// The actions of a session that sends through `sink`, a link its one owner holds, opened with
/// `params` on `clock`, built in one cell of the heap with the gate they send through, and the
/// link's hold, which owns the link and the actions' cell and retires the gate before it lets the
/// link go: what [`owned_actions`] makes beside a pump, for a holder that reads the link otherwise
/// or sends through it alone. The session takes a slot of its runtime's table of gates, its key
/// the program's ([`HeldKey`]). [`HeldRefused::Heap`] when the heap has no room for the cell or
/// the actions' halves, [`HeldRefused::Gates`] when the runtime's table is full, the link let go
/// of either way.
#[cfg(feature = "held-sessions")]
pub fn held_actions<C, D, K>(
    sink: CellOwner<D, K::LinkCount>,
    params: SessionInitParams,
    clock: CoopTime<C>,
) -> Result<HeldParts<C, D, K>, HeldRefused>
where
    C: ClockSource + 'static,
    D: ?Sized + DynSink,
    K: LockKind,
    K::Word: GateWord,
    // The halves are written in cells of the heap, as [`owned_actions`] states it.
    K::Halves: HeapHalves,
{
    let time = clock.clone();
    // The session's own table: its cell and its hold each keep a count on it, so it outlives every
    // place on its gate, and a build that makes no owned session keeps no table anywhere.
    let gates = crate::gates::new_gates().ok_or(HeldRefused::Heap)?;
    let claim = CellRc::<GatedActions<C, D, K>, K::LinkCount>::claim_of(&HeapCells)
        .ok_or(HeldRefused::Heap)?;
    // SAFETY: the table keeps its gates while a count on it is held, the cell's among them, so the
    // gate lies as long as any place on it; the link's hold retires it before the owner lets the
    // link go.
    let row =
        unsafe { gates.place::<K::Word, D>(NonNull::from(&*sink)) }.ok_or(HeldRefused::Heap)?;
    // SAFETY: on `Ok` both fields are written whole: the actions over the gate's place, then a count
    // on the table. On `Err` nothing was written, and the gate is retired, no link behind it.
    let (whole, ()) = unsafe {
        claim.try_made(|place: &mut MaybeUninit<GatedActions<C, D, K>>| {
            let at = place.as_mut_ptr();
            // Each half is written in its cell of the heap where it stays: made as values and
            // moved there, the kernel and the link's state were the largest frame of an image
            // that opens a session from a task.
            let actions = SessionLinkActions::build_placed(row, params, clock, |halves| {
                // Within the block's contract: `write` leaves each half whole at the place it is
                // handed, two cells apart that hold nothing yet.
                K::Halves::both_written(|link, kernel| halves.write(link, kernel))
                    .ok_or(HeapRefused)
            })
            .inspect_err(|_| {
                row.retire();
            })?;
            addr_of_mut!((*at).actions).write(actions);
            addr_of_mut!((*at)._gates).write(gates.clone());
            Ok::<_, HeapRefused>(())
        })?
    };
    // SAFETY: the cell was made just now, so its handle is the one on it.
    let owner = unsafe { CellOwner::of_only_unchecked(whole) };
    // SAFETY: the actions are a field of the owner's value.
    let actions_at = unsafe { addr_of_mut!((*NonNull::from(&*owner).as_ptr()).actions) };
    let (slot, generation) = match time.gates().claim(actions_at.cast_const().cast()) {
        Ok(key) => key,
        Err(refused) => {
            // The link goes first, its gate retired, then the actions and the gate.
            drop(FaceLinkCell::new(row, sink));
            drop(owner);
            return Err(match refused {
                ClaimRefused::Full(full) => HeldRefused::Gates(full),
                ClaimRefused::Heap => HeldRefused::Heap,
            });
        }
    };
    let key = HeldKey::<C, D, K>::new(slot, generation);
    // SAFETY: the actions lie in the owner's cell, which the hold keeps and lets go of only after
    // every part of the session that holds this handle went: the pump goes before the hold
    // (`OwnedPump`, `OwnedLinkParts`).
    let actions = unsafe { CoopActions::of_place(NonNull::new_unchecked(actions_at)) };
    let owner = ActionsOwner {
        head: owner.into_head(),
        key,
        time,
    };
    // SAFETY: `owner` owns the cell of the actions, which keeps a count on the table the gate
    // `row` was placed on lies in.
    let held = unsafe { GatedHold::new(FaceLinkCell::new(row, sink), Some(owner)) };
    Ok((actions, held, key))
}

/// The actions of a session over `opened`, a link of a closed set its sink owns (sent through as
/// `D`, read through the pump `P`), opened with `params` on `clock`, built in one cell of the
/// heap with the gate they send through ([`held_actions`]): the key a program reads the session
/// through, and what the session's task keeps of the link and the actions
/// ([`OwnedLinkParts`]). Refused as [`held_actions`] is, the link let go of.
#[cfg(feature = "held-sessions")]
pub fn owned_actions<C, D, K, P>(
    opened: OpenedLink<P, K::LinkCount>,
    params: SessionInitParams,
    clock: CoopTime<C>,
) -> Result<OwnedSession<C, D, K, P>, HeldRefused>
where
    C: ClockSource + 'static,
    D: ?Sized + DynSink,
    K: LockKind,
    P: SharedPump<K::LinkCount, Sink = D>,
    K::Word: GateWord,
    // The halves' form, and not a bound on the runtime: a bound on the runtime would stand for its
    // `SessionRuntime` impl too and leave the runtime's associated types (`LinkPlace`,
    // `ActionsHandle`) unresolved here.
    K::Halves: HeapHalves,
{
    // SAFETY: the pump and the sink's hold go together into the parts, which drop the pump first.
    let (sink, pump) = unsafe { opened.into_parts() };
    let (actions, held, key) = held_actions::<C, D, K>(sink, params, clock)?;
    Ok((
        key,
        OwnedLinkParts {
            pump,
            actions,
            held,
        },
    ))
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
#[cfg(feature = "held-sessions")]
pub struct OwnedPump<C, D, K, L = OwnedLink<D, <K as LockKind>::LinkCount>>
where
    C: ClockSource,
    D: ?Sized + DynSink,
    K: LockKind,
    L: SessionDatagramLink,
{
    pump: SessionPump<C, L, D, DefaultRouter, K>,
    held: SessionLinkHold<C, D, K>,
}

#[cfg(feature = "held-sessions")]
impl<C, D, K, L> OwnedPump<C, D, K, L>
where
    C: ClockSource,
    D: ?Sized + DynSink,
    K: LockKind,
    L: SessionDatagramLink,
{
    /// The session over `link`, the parts of a link and its actions [`owned_actions`] made, as
    /// `SessionPump::try_new` builds it. `None` when the pump is refused room, the link and the
    /// actions let go of then, after the pump's references.
    pub fn try_new(
        runtime: CoopRuntime<C, D, K>,
        link: OwnedLinkParts<C, D, K, L>,
        entropy: EntropyOf<C, D, K>,
        config: SessionDriveConfig,
    ) -> Option<Self> {
        let OwnedLinkParts {
            pump,
            actions,
            held,
        } = link;
        let pump = SessionPump::try_new(runtime, pump, actions, entropy, config)?;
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

    /// The session's receive ([`SessionPump::receive`]): what a build that counts the paths of
    /// the units it read reads them off (`UnicastRx::path_counts`).
    pub fn receive(&self) -> &UnicastRx<DefaultRouter> {
        self.pump.receive()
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
#[cfg(feature = "held-sessions")]
async fn owned_session_steps<C, D, K, L, F>(
    runtime: CoopRuntime<C, D, K>,
    link: OwnedLinkParts<C, D, K, L>,
    entropy: EntropyOf<C, D, K>,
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
    let Some(mut pump) = OwnedPump::try_new(runtime, link, entropy, config) else {
        return DriverOutcome::Refused;
    };
    loop {
        if let Some(outcome) = pump.step(&mut on_event) {
            return outcome;
        }
        yield_now().await;
    }
}

/// Spawn the session over `link`, the parts of a link and its actions [`owned_actions`] made, onto
/// `local`: the task holds the link's hold and lets the link and the actions go as it ends, after
/// the session's pump. A key the program keeps past the session reads nothing.
#[cfg(feature = "held-sessions")]
pub fn spawn_owned_session<C, D, K, L, F>(
    local: &CoopLocalSet<C>,
    link: OwnedLinkParts<C, D, K, L>,
    entropy: EntropyOf<C, D, K>,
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
        runtime, link, entropy, config, on_event,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::rc::Rc;
    use core::cell::Cell;
    use wz_session_core::link::{LinkSendOutcome, LostCause};
    use wz_session_core::reliability::Reliability;

    use crate::link_cells::{CellRc, OneTask};
    #[cfg(feature = "held-sessions")]
    use {
        crate::link_cells::CellRef, alloc::vec,
        wz_session_core::session_init_params::SessionInitParams,
        wz_session_core::signing_key::SigningKey,
    };

    #[cfg(feature = "held-sessions")]
    #[derive(Clone, Copy)]
    struct Stopped;
    #[cfg(feature = "held-sessions")]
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
        fn service_within(&self, _max_wait_us: u64) {}
        fn uses_wake_budget(&self) -> bool {
            false
        }
        fn next_unit(&self) -> Option<crate::session_drive::HeldUnit> {
            None
        }

        fn unit_over(
            &self,
            _unit: crate::session_drive::HeldUnit,
            _after: crate::session_drive::AfterUnit,
        ) -> bool {
            false
        }
        fn lost(&self) -> Option<LostCause> {
            None
        }
    }

    impl BoxedLinkDriver for Dropping {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    #[cfg(feature = "held-sessions")]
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
            cookie: wz_session_core::session_init_params::cookie_bytes([0u8; 16]),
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
    #[cfg(feature = "held-sessions")]
    #[test]
    fn an_owned_link_goes_once_with_its_hold_and_its_actions_reach_it_no_more() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let opened = crate::ip_link::owned_opened(whole);
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (key, link) =
            owned_actions::<Stopped, Dropping, crate::sync::Shared, _>(opened, params(), clock)
                .expect("the heap has room");
        let reaches = || {
            runtime
                .held(key)
                .with(|actions| actions.link.tx.place().resolve().is_some())
        };
        assert_eq!(
            reaches(),
            Some(true),
            "CONTROL: the actions reach the link through the gate"
        );
        // The pump's reference and the session's handle on the actions go with the rest of the
        // parts at the block's end, the hold kept.
        let held = {
            let OwnedLinkParts { pump, held, .. } = link;
            // SAFETY: the copy is read while the hold, which owns the link, lives.
            let read = unsafe { pump.reference() };
            assert!(
                core::ptr::eq(CellRef::as_ptr(&read), held.link()),
                "the pump reads the link the hold owns"
            );
            held
        };
        assert_eq!(drops.get(), 0, "the pump's reference lets nothing go");
        assert_eq!(
            reaches(),
            Some(true),
            "the actions stand while the hold does"
        );
        drop(held);
        assert_eq!(drops.get(), 1, "the hold let the link go, once");
        assert_eq!(reaches(), None, "the actions went with the hold");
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
        let Ok(opened) = crate::ip_link::owned_link(whole) else {
            panic!("the one handle on its cell is its owner's");
        };
        let sink = opened.into_sink();
        assert_eq!(drops.get(), 0, "the pump's reference lets nothing go");
        drop(sink);
        assert_eq!(drops.get(), 1, "the sink lets the link go, once");
    }

    /// A source that answers sevens: the session draws its nonce from it and nothing here reads
    /// the value.
    #[cfg(feature = "held-sessions")]
    struct Sevens;

    #[cfg(feature = "held-sessions")]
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
    #[cfg(feature = "held-sessions")]
    #[test]
    fn an_owned_pump_steps_its_session_and_lets_its_link_go_once_as_it_is_dropped() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let (key, link) = owned_actions::<Stopped, Dropping, crate::sync::Shared, _>(
            crate::ip_link::owned_opened(whole),
            params(),
            clock,
        )
        .expect("the heap has room");
        let entropy =
            crate::session_runtime::SessionEntropy::try_new(Sevens).expect("the heap has room");
        let mut pump = OwnedPump::try_new(
            runtime.retyped(),
            link,
            entropy,
            SessionDriveConfig {
                timeouts: wz_session_core::session_timeouts::SessionTimeouts::from_build(),
                role: crate::session_drive::SessionRole::Acceptor,
                max_iters: Some(1),
            },
        )
        .expect("the heap has room");
        pump.runtime().run_until_idle();
        let _ = pump.step(&mut |_event: IterationEvent<'_, '_>| {});
        assert_eq!(
            runtime
                .held(key)
                .with(|actions| actions.link.tx.place().resolve().is_some()),
            Some(true),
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
            !runtime.held(key).stands(),
            "the actions went with the pump's hold: the program's key reads nothing"
        );
    }

    /// The hold outlives every handle on the actions and still retires their gate where it lies:
    /// it owns the actions' cell, which it gives back only after it let the link go. A hold that
    /// gave the cell back first would retire a gate in a cell given back here, which a run under a
    /// memory checker reports; turned red as it runs by a hold that lets the link go before it is
    /// dropped, or twice, or keeps the actions after.
    #[cfg(feature = "held-sessions")]
    #[test]
    fn a_hold_that_outlives_the_actions_retires_their_gate_and_lets_the_link_go_once() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let runtime = CoopRuntime::try_new(Stopped).expect("the heap has room");
        let (key, link) = owned_actions::<Stopped, Dropping, crate::sync::Shared, _>(
            crate::ip_link::owned_opened(whole),
            params(),
            CoopTime::new(&runtime),
        )
        .expect("the heap has room");
        // The parts' handle on the actions counts nothing: only the hold lets anything go.
        let OwnedLinkParts { held, .. } = link;
        assert_eq!(drops.get(), 0, "the actions let nothing of the link go");
        assert!(runtime.held(key).stands(), "the hold keeps the actions");
        drop(held);
        assert_eq!(drops.get(), 1, "the hold let the link go, once");
        assert!(!runtime.held(key).stands(), "and the actions after it");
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
        let Ok(opened) = crate::ip_link::owned_behind_tables(whole) else {
            panic!("the one handle on its cell is its owner's");
        };
        // SAFETY: the pump is read while the sink, kept to the test's end, lives.
        let (sink, pump) = unsafe { opened.into_parts() };
        assert!(
            !pump.recv_with(&mut |_| {}),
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

    /// A link a stack handed on as its own type is read behind its tables in the same cell, by the
    /// same owner (`ip_link::opened_behind_tables`): the pump reads it behind the session link's
    /// table and the sink sends through it and lets it go, once. Turned red by a hand-over that
    /// lets the link go, or keeps a second owner that lets it go again.
    #[test]
    fn a_link_of_its_own_type_is_read_behind_its_tables_by_the_same_owner() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let Ok(opened) = crate::ip_link::owned_link(whole) else {
            panic!("the one handle on its cell is its owner's");
        };
        let at = core::ptr::from_ref::<Dropping>(&**opened.sink()).cast::<u8>();
        let opened = crate::ip_link::opened_behind_tables(opened);
        assert_eq!(drops.get(), 0, "the hand-over lets nothing go");
        assert!(
            core::ptr::eq(
                core::ptr::from_ref::<dyn BoxedLinkDriver>(&**opened.sink()).cast::<u8>(),
                at
            ),
            "the link stays where it lies"
        );
        // SAFETY: the pump is read while the sink, kept to the test's end, lives.
        let (sink, pump) = unsafe { opened.into_parts() };
        assert!(
            !pump.recv_with(&mut |_| {}),
            "the pump reads the link behind its table"
        );
        assert!(matches!(
            sink.send_blocking(&[], Reliability::Reliable),
            LinkSendOutcome::Sent
        ));
        drop(sink);
        assert_eq!(drops.get(), 1, "the sink lets the link go, once");
    }

    /// Actions over a sink one owner holds reach the link while its hold stands, and the hold lets
    /// the link go once, the actions reaching it no more after: the actions keep no link of their
    /// own. Turned red by actions that keep the link past the hold, or a hold that lets it go twice.
    #[cfg(feature = "held-sessions")]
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
        let (actions, hold, key) =
            held_actions::<Stopped, Dropping, crate::sync::Shared>(owner, params(), clock)
                .expect("the heap has room");
        assert!(
            actions.link.tx.place().resolve().is_some(),
            "the actions reach the link while its hold stands"
        );
        assert_eq!(
            runtime
                .held(key)
                .with(|read| core::ptr::eq(read, &*actions)),
            Some(true),
            "the program's key reads the actions the session's own handle names"
        );
        // The session's own handle counts nothing, so it keeps nothing past the hold.
        assert_eq!(drops.get(), 0);
        drop(hold);
        assert_eq!(drops.get(), 1, "the hold lets the link go, once");
        assert_eq!(
            runtime.held(key).with(|_| ()),
            None,
            "and the program's key reads nothing after"
        );
    }

    /// A runtime holds the gates of as many held sessions as it holds tasks: a reserved runtime of
    /// one task refuses a second session, naming that bound, the link let go of, and takes one
    /// again once the first went. Turned red by a table that holds past its bound, a refusal that
    /// names another, or a refused link kept.
    #[cfg(feature = "held-sessions")]
    #[test]
    fn a_reserved_runtime_refuses_a_held_session_past_its_tasks_naming_them() {
        let runtime = CoopRuntime::try_reserved(
            Stopped,
            crate::RuntimeRows {
                tasks: 1,
                task_bytes: 64,
                timers: 0,
            },
        )
        .expect("the heap has room");
        let held_one = |drops: &Rc<Cell<u32>>| {
            let whole =
                CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
            let Ok(owner) = CellOwner::of_only(whole) else {
                panic!("a cell made just now has one handle");
            };
            held_actions::<Stopped, Dropping, crate::sync::Shared>(
                owner,
                params(),
                CoopTime::new(&runtime),
            )
        };
        let first_drops = Rc::new(Cell::new(0));
        let first = held_one(&first_drops).expect("the first session's gate");
        let second_drops = Rc::new(Cell::new(0));
        assert_eq!(
            held_one(&second_drops).err(),
            Some(HeldRefused::Gates(GatesFull { bound: 1 })),
            "a second session past the runtime's one task"
        );
        assert_eq!(
            second_drops.get(),
            1,
            "the refused session's link was let go of"
        );
        drop(first);
        assert_eq!(first_drops.get(), 1);
        assert!(
            held_one(&second_drops).is_ok(),
            "the gate the first session let go of is taken again"
        );
    }

    /// A count on a gate table, for a test that places a link on it.
    fn test_gates() -> GatesRef {
        crate::gates::new_gates().expect("the heap has room")
    }

    /// A link placed on a gate of a table resolves through its place while its hold
    /// stands, and once the hold goes the place resolves to nothing and the link is let go of once:
    /// the place counts nothing, and reads past its hold the gate's word, which the table keeps
    /// while the test holds a count on it. CONTROL: the table holds the gate live while the hold
    /// stands. Turned red by a place that resolves past its hold, a hold that leaves the gate live,
    /// or one that lets the link go twice or not at all.
    #[test]
    fn a_row_placed_link_resolves_until_its_hold_lets_it_go() {
        let drops = Rc::new(Cell::new(0));
        let whole =
            CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let Ok(owner) = CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        let gates = test_gates();
        // SAFETY: the test keeps `gates`, a count on the table, past its every read of the place.
        let (place, hold) = unsafe { row_placed::<Dropping, crate::sync::Shared>(owner, &gates) }
            .expect("the heap has room");
        assert!(
            place.resolve().is_some(),
            "the place reaches the link its hold owns"
        );
        assert_eq!(
            gates.live::<<crate::sync::Shared as LockKind>::Word>(),
            1,
            "CONTROL: the table holds the gate live"
        );
        assert_eq!(drops.get(), 0);
        drop(hold);
        assert!(place.resolve().is_none(), "the hold retired the place");
        assert_eq!(drops.get(), 1, "and let the link go, once");
        assert_eq!(
            gates.live::<<crate::sync::Shared as LockKind>::Word>(),
            0,
            "and the gate holds no live link"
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
        let gates = test_gates();
        // SAFETY: the place is read only before the hold is dropped.
        let (place, hold) = unsafe { row_placed::<Dropping, crate::sync::Shared>(owner, &gates) }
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
    /// place and lets the link go once, and the place read after reads the gate's word, which the
    /// table keeps while the test holds a count on it. CONTROL: the table holds the gate live while
    /// the hold stands. Turned red by a typed hold that keeps the link or leaves the gate live past
    /// its drop, or a place that reaches the link after.
    #[test]
    fn a_held_link_placed_in_a_row_reads_as_its_own_type_until_its_hold_goes() {
        use crate::session_drive::HoldsLink;

        let drops = Rc::new(Cell::new(0));
        // SAFETY: the held link's reference is read while its owner, held beside it here, lives.
        let (owner, typed) = unsafe {
            <dyn BoxedLinkDriver as HoldsLink<Dropping, OneTask>>::hold(Dropping(drops.clone()))
        }
        .expect("the heap has room");
        let gates = test_gates();
        // SAFETY: the test keeps `gates`, a count on the table, past its every read of the place.
        let (place, hold) =
            unsafe { row_placed::<dyn BoxedLinkDriver, crate::sync::Shared>(owner, &gates) }
                .expect("the heap has room");
        let typed: TypedHold<Dropping, dyn BoxedLinkDriver, crate::sync::Shared> =
            TypedHold { typed, _hold: hold };
        assert!(
            !typed.recv_with(&mut |_| {}),
            "the typed hold reads the link as its own type"
        );
        assert!(place.resolve().is_some(), "and the place reaches it");
        assert_eq!(
            gates.live::<<crate::sync::Shared as LockKind>::Word>(),
            1,
            "CONTROL: the table holds the gate live"
        );
        drop(typed);
        assert!(
            place.resolve().is_none(),
            "the hold's drop retired the place"
        );
        assert_eq!(drops.get(), 1, "and let the link go, once");
        assert_eq!(
            gates.live::<<crate::sync::Shared as LockKind>::Word>(),
            0,
            "and the gate holds no live link"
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
        // SAFETY: the held link's reference is read while its owner, held beside it here, lives.
        let held = unsafe {
            <dyn BoxedLinkDriver as HoldsLink<Dropping, OneTask>>::hold(Dropping(drops.clone()))
        }
        .expect("the heap has room");
        let gates = test_gates();
        // SAFETY: the place is read only before the typed hold is dropped.
        let (place, typed) = unsafe {
            place_held::<Dropping, dyn BoxedLinkDriver, crate::sync::Shared>(held, &gates)
        }
        .expect("the heap has room");
        assert!(
            !typed.recv_with(&mut |_| {}),
            "the typed hold reads the link"
        );
        assert!(place.resolve().is_some(), "and the place reaches it");
        drop(typed);
        assert_eq!(drops.get(), 1, "the hold let the link go, once");
    }
}
