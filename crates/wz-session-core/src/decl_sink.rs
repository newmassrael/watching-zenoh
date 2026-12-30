// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Declare-event delivery seam (`DeclView` accessor contract + `DeclSink`
//! / `UndeclSink` traits + the `alloc`-only `BoxedDeclSink` /
//! `BoxedUndeclSink` closure adapters) for the application-layer
//! peer-declaration observer registries.
//!
//! Model B (statechart-event) callback architecture, the control-plane
//! sibling of the data-plane [`crate::sink`] seam: a remote-declaration
//! registry (`RemoteSubscriberRegistry` / `RemoteQueryableRegistry` /
//! the liveliness-token `LivelinessRegistry`) fans each inbound
//! `Declare(DeclX)` / `Declare(UndeclX)` to its installed observers
//! through a Dependency-Inversion seam rather than a hard-coded
//! `Vec<Box<dyn FnMut(&DeclXOwned, &str)>>` + `Vec<Box<dyn FnMut(&UndeclX)>>`
//! pair, so one registry implementation backs both profiles
//! (ARCHITECTURE.md §2.4 static-first, dynamic-opt-in):
//!
//! - **AP / `alloc` on** — `BoxedDeclSink` / `BoxedUndeclSink` wrap
//!   heap closures; the registry stores homogeneous observer lists,
//!   type-erasing arbitrary capturing closures via the heap (the
//!   dynamic-opt-in side).
//! - **MCU / `alloc` off** — the consumer (a hand-written app, or the
//!   SCE-Mesh / wz-standalone switchboard generator) supplies closed
//!   `enum`s whose variants route to codegen'd statechart ingress; each
//!   impls [`DeclSink`] / [`UndeclSink`] with no heap. wz provides only the
//!   traits + the AP adapters; the no-heap sinks are the consumer's
//!   (generated or hand-written) types.
//!
//! **One shared seam across subscriber / queryable / liveliness-token.**
//! The three peer-declaration wire records (`DeclSubscriberOwned`,
//! `DeclQueryableOwned`, `DeclTokenOwned`) are field-identical
//! (`{ header, id, keyexpr }`), and the only application-facing data a
//! declaration carries is `(id, resolved-keyexpr)` — so a single
//! [`DeclView`] models "a peer declared an entity"; the entity *kind* is
//! carried by which registry the sink is installed on, exactly as
//! [`crate::sink::SampleRef`] is topic-agnostic. The matching
//! undeclaration carries only `id`, so [`UndeclSink`] takes a bare `u64`
//! scalar (the control-plane analogue of the reply seam's
//! `on_final(rid)`), no view needed.
//!
//! The resolved keyexpr is computed by the registry dispatch (the wire
//! record's `keyexpr` is the un-resolved mapping form), so the dispatch
//! builds a [`BorrowedDecl`] from `(decl.id, resolved)` and hands it as
//! `&dyn DeclView`; there is no separate owned projection type. The
//! liveliness *subscriber* registry is NOT covered here — it delivers a
//! `LivelinessSample` (Put/Delete state), a different shape.

#[cfg(feature = "alloc")]
use alloc::boxed::Box;

use crate::bounded::{BoundedVec, Profile, SeqBacking, SeqGrow, Storage, VecColumn, VecRows};
use crate::caps;
use crate::registry_error::RegisterError;

/// Read-only accessor contract for an inbound peer declaration handed to
/// a [`DeclSink`]. The delivery currency (passed as `&dyn DeclView`); a
/// contract rather than a new data representation, so the dispatch's
/// [`BorrowedDecl`] `impl`s it (DIP + ISP). Object-safe; the impls return
/// borrows tied to the source, so delivery stays heap-free and copy-free.
///
/// Both accessors are unconditional plain types: every peer declaration
/// is identified by its `id` and the `keyexpr` it was declared on (the
/// resolved literal, peer DECLARE-table lookup already applied).
pub trait DeclView {
    /// Peer-assigned declaration id (the `DeclX.id` wire field; the
    /// matching `UndeclX` carries the same id).
    fn id(&self) -> u64;
    /// Resolved keyexpr literal the entity was declared on.
    fn keyexpr(&self) -> &str;

    /// The key of the session's key arena [`Self::keyexpr`] is the whole text of, when the
    /// declaration's row keeps it there: what a holder that reads the key past the call holds a
    /// count of, as [`SampleRef::held`](crate::sink::SampleRef::held). `None`,
    /// the provided answer, for a key kept nowhere else.
    fn keyexpr_held(&self) -> Option<&crate::key_arena::KeyRef> {
        None
    }
}

/// A [`DeclView`] over loose borrowed fields — the canonical impl the
/// registry dispatch builds from `(decl.id, resolved-keyexpr)`. One
/// `DeclView` impl; not the delivery currency itself (that is
/// `&dyn DeclView`).
pub struct BorrowedDecl<'a> {
    /// Peer-assigned declaration id.
    pub id: u64,
    /// Resolved keyexpr literal.
    pub keyexpr: &'a str,
    /// The key of the session's key arena the declaration's row keeps `keyexpr` in, when it is
    /// one ([`DeclView::keyexpr_held`]).
    pub held: Option<&'a crate::key_arena::KeyRef>,
}

impl DeclView for BorrowedDecl<'_> {
    fn id(&self) -> u64 {
        self.id
    }
    fn keyexpr(&self) -> &str {
        self.keyexpr
    }
    fn keyexpr_held(&self) -> Option<&crate::key_arena::KeyRef> {
        self.held
    }
}

/// Declaration sink: the Dependency-Inversion seam a remote-declaration
/// registry fans inbound `Declare(DeclX)` records to. See the [module
/// docs](self) for the AP (`BoxedDeclSink`) vs MCU (consumer-supplied
/// closed `enum`) backing contract.
///
/// R311kj — RE-ENTRANCY: the production dispatch invokes this while the
/// owning registry (and on the AP profile the WHOLE
/// `ApplicationLayerObserver` mutex) is held, so a DIRECT sink install
/// must NOT call back into any observer-locking session API or it
/// self-deadlocks (std Mutex) / RefCell-panics (MCU). R311lc — the
/// Session-tier `declare_remote_*_listener` surfaces install DEFERRED
/// staging sinks (see the `deferred_fire` module) whose user callback
/// runs outside the observer lock with NO re-entrancy constraint; the
/// inline contract here remains exactly for hand-installed sinks on the
/// raw registries.
pub trait DeclSink {
    /// Whether the sink type makes a value at all. One that makes none
    /// ([`crate::slot_observer::NoSink`]) is installed in no list, so what would tell its
    /// observers leaves the build.
    const OBSERVES: bool = true;

    /// The observer the holder of a table of these keeps of its own ([`OwnDeclSink`]): `()` where
    /// it has none.
    type Own: OwnDeclSink;

    /// Observe one inbound peer declaration. The [`DeclView`] is borrowed
    /// for the duration of the call only.
    fn on_declared(&mut self, decl: &dyn DeclView);

    /// The table refused a declaration of the peer's, which no [`Self::on_declared`] tells: past its
    /// rows, or the room its keys are kept in. `keyexpr` is the key it was on, `None` for one too long
    /// to be read. The provided answer is an observer that keeps no picture of what the peer holds.
    fn on_refused(&mut self, _keyexpr: Option<&str>) {}
}

/// The observer a table's holder keeps of its own: told each declaration ahead of the installed
/// observers, from a place in the table and no row of its list. An engine that watched by an
/// installed observer would take one of the application's [`caps::MAX_DECL_OBSERVERS`], go without
/// where they were spent, and write the rows' memory at every open.
pub trait OwnDeclSink: Default + crate::bounded::ZeroEmpty {
    /// Whether the holder has one, so that a table of none builds no view to tell it.
    const TOLD: bool;

    /// As [`DeclSink::on_declared`].
    fn on_declared(&mut self, decl: &dyn DeclView);
}

impl OwnDeclSink for () {
    const TOLD: bool = false;

    fn on_declared(&mut self, _decl: &dyn DeclView) {}
}

/// Undeclaration sink: the seam a remote-declaration registry fans
/// inbound `Declare(UndeclX)` records to. The undeclaration carries only
/// the `id` (the peer identifies the prior declaration by id; the wire
/// `UndeclX` body has no keyexpr), so this is a bare scalar — the
/// control-plane analogue of the reply seam's `on_final(rid)`.
/// Carries the same R311kj inline re-entrancy constraint (and the same
/// R311lc deferred Session-tier alternative) as [`DeclSink`].
pub trait UndeclSink {
    /// Whether the sink type makes a value at all ([`DeclSink::OBSERVES`]).
    const OBSERVES: bool = true;

    /// Observe one inbound peer undeclaration, identified by its `id`.
    fn on_undeclared(&mut self, id: u64);

    /// Observe one inbound peer undeclaration with the declaration it retracts, as the table that
    /// held it read it as it let the row go: its id and the key it was declared on, so a sink
    /// judges the retraction by the key as it judged the declaration. A registry that keeps the
    /// rows it is told of (a peer's subscribers and queryables) hands this; one that keeps none
    /// hands the bare id ([`Self::on_undeclared`]). The provided answer reads the id alone.
    fn on_undeclared_of(&mut self, undecl: &dyn DeclView) {
        self.on_undeclared(undecl.id());
    }
}

/// One keyed observer slot in a [`DeclObserverPair`] list: the
/// pair-local monotonic id (the removal currency `install_*` returns —
/// the same list-local-id pattern as the matching plane's
/// `MatchingWatchList`, not a wire id) + the sink it keys.
pub(crate) struct KeyedSink<S> {
    pub(crate) id: u64,
    sink: S,
}

/// R311gb (Track 2) — the shared declaration-observer mechanism for the
/// three `DeclSink` / `UndeclSink` registries
/// ([`crate::declare::subscriber::RemoteSubscriberRegistry`],
/// [`crate::declare::queryable::RemoteQueryableRegistry`],
/// [`crate::declare::liveliness::LivelinessRegistry`]).
///
/// Each of those registries observes a distinct `Declare` sub-type (and
/// the subscriber / queryable ones additionally track a peer-`declared`
/// membership table), but their **observer-list machinery is identical**:
/// a bounded `on_decl` list of [`DeclSink`]s + a bounded `on_undecl` list
/// of [`UndeclSink`]s, installed at startup and fanned in registration
/// order on every matching inbound declare. Rather than copy that
/// machinery into each registry (the R311hf state triplicated it), they
/// **compose** this one component — the SSOT for the 2-list observer
/// fan-out — and keep only their own dispatch + membership state. The
/// registries' public named methods (`on_subscriber_declared_sink`, …)
/// stay as thin delegators so consumer ergonomics are unchanged; the
/// separation into distinct registry *types* (the deliberate
/// scope-boundary decision) is preserved.
///
/// R311lb — observers are id-keyed: `install_*` returns the pair-local
/// id and `uninstall_*` removes by it, so a Session-tier listener handle
/// (the deferred-fire decl listeners, R311lc) can undeclare its staging
/// sinks instead of leaking dead entries against
/// [`caps::MAX_DECL_OBSERVERS`]. Removal preserves registration order
/// for the surviving observers ([`BoundedVec::retain`]).
///
/// No-alloc: both lists are [`BoundedVec`] capped at
/// [`caps::MAX_DECL_OBSERVERS`]; `fire_*` split nothing and allocate
/// nothing, so the whole component is the MCU no-heap control plane.
pub struct DeclObserverPair<D: DeclSink, U: UndeclSink, P: Storage = Profile> {
    on_decl: P::VecColumn<KeyedSink<D>, { caps::MAX_DECL_OBSERVERS }>,
    on_undecl: P::VecColumn<KeyedSink<U>, { caps::MAX_DECL_OBSERVERS }>,
    /// Where the two lists' rows lie, which the pair lends each list for each operation
    /// ([`Storage::Lend`]): the handle its description's walk wrote on the lent and the region
    /// policies, and nothing where each list keeps its rows itself.
    rows: P::Lend<DeclObserverRows<D, U>>,
    /// The most observers each list admits (`MAX_DECL_OBSERVERS`): what the creator of the
    /// registry resolved ([`Self::limit_to`]), the build's value until it does. A growable list
    /// refuses nothing by its storage, so this is what bounds it; where the build fixes the
    /// bound to the storage's capacity it is held in no byte and the storage refuses alone.
    quota: crate::limits::MaxDeclObserversHeld,
    /// Monotonic id source shared by both lists (ids are unique within
    /// the pair, so a caller cannot cross-cancel a decl observer with
    /// an undecl id that happens to collide).
    next_id: u64,
}

// Read by the registries a storage profile compiles (`slot_observer`), so it is there with them.
#[cfg(feature = "storage-profile")]
impl<D: DeclSink, U: UndeclSink, P: Storage> DeclObserverPair<D, U, P> {
    /// The bytes one observer of each of the two lists takes.
    pub(crate) const ROW_BYTES: usize =
        core::mem::size_of::<KeyedSink<D>>().saturating_add(core::mem::size_of::<KeyedSink<U>>());
}

impl<D: DeclSink, U: UndeclSink, P: Storage> Default for DeclObserverPair<D, U, P> {
    fn default() -> Self {
        Self {
            on_decl: VecColumn::empty(),
            on_undecl: VecColumn::empty(),
            rows: Default::default(),
            quota: crate::limits::MaxDeclObserversHeld::build_default(),
            next_id: 0,
        }
    }
}

impl<D: DeclSink, U: UndeclSink> DeclObserverPair<D, U, Profile> {
    /// Empty observer pair of this build's storage profile. `const` so a registry
    /// may hold it in a `const` / `static` slot.
    pub const fn new() -> Self {
        Self {
            on_decl: BoundedVec::new(),
            on_undecl: BoundedVec::new(),
            rows: (),
            quota: crate::limits::MaxDeclObserversHeld::build_default(),
            next_id: 0,
        }
    }
}

/// The rows of a [`DeclObserverPair`], each list's at the build's bound, what names, as a type, the
/// rows its handle lends it ([`Storage::Lend`]). Of no policy: a list's row is a sink and its id.
pub struct DeclObserverRows<D, U> {
    pub(crate) on_decl: VecRows<KeyedSink<D>, { caps::MAX_DECL_OBSERVERS }>,
    pub(crate) on_undecl: VecRows<KeyedSink<U>, { caps::MAX_DECL_OBSERVERS }>,
}

// SAFETY: both lists' rows are `MaybeUninit`, valid as any bytes, holding no value until placed.
unsafe impl<D, U> crate::bounded::ZeroEmpty for DeclObserverRows<D, U> {}

/// The lines a description holds for one [`DeclObserverPair`], at most: its handle, where its
/// policy's sets lend by one, and its two lists' rows.
pub const DECL_OBSERVER_LINES: usize = 3;

// SAFETY: of a policy whose sequences are empty at all zero bytes (`ZeroSeqs`): each list is one
// of no rows, the place of its rows one of none (`Storage::Lend` is `ZeroEmpty`), the quota a
// `Limited` (`ZeroEmpty`) admitting nothing until the session states it, and the id source zero.
// Nothing drops a value, each list holding none.
unsafe impl<D: DeclSink, U: UndeclSink, P: crate::bounded::ZeroSeqs> crate::bounded::ZeroEmpty
    for DeclObserverPair<D, U, P>
{
}

impl<D: DeclSink, U: UndeclSink, P: crate::bounded::Described> DeclObserverPair<D, U, P> {
    /// The description of a pair at `at`: its handle, where its policy's sets lend by one, and the
    /// lines of its two lists' rows, each lent the session's `MAX_DECL_OBSERVERS` by a plan
    /// (`RowCount::DeclWatchers`). A pair is written as [`Default`] makes it before it is lent,
    /// and held to the session's limit after ([`Self::limit_to`]).
    pub const fn places(at: usize) -> crate::bounded::RegionLines<DECL_OBSERVER_LINES> {
        type Column<Q, S> = <Q as Storage>::VecColumn<KeyedSink<S>, { caps::MAX_DECL_OBSERVERS }>;
        let decl = at
            .wrapping_add(core::mem::offset_of!(Self, on_decl))
            .wrapping_add(<Column<P, D> as VecColumn<KeyedSink<D>>>::LINE_AT);
        let undecl = at
            .wrapping_add(core::mem::offset_of!(Self, on_undecl))
            .wrapping_add(<Column<P, U> as VecColumn<KeyedSink<U>>>::LINE_AT);
        crate::bounded::RegionLines::EMPTY
            .set_handle::<P>(at.wrapping_add(core::mem::offset_of!(Self, rows)))
            .seq(
                crate::bounded::set_column::<P, KeyedSink<D>>(
                    decl,
                    <Column<P, D> as VecColumn<KeyedSink<D>>>::ROWS,
                )
                .counted(crate::bounded::RowCount::DeclWatchers),
            )
            .seq(
                crate::bounded::set_column::<P, KeyedSink<U>>(
                    undecl,
                    <Column<P, U> as VecColumn<KeyedSink<U>>>::ROWS,
                )
                .counted(crate::bounded::RowCount::DeclWatchers),
            )
    }
}

// The rows a pair lends its lists lie apart from both, so neither list's own drop reaches them:
// the pair drops them, where they lie, as it goes.
impl<D: DeclSink, U: UndeclSink, P: Storage> Drop for DeclObserverPair<D, U, P> {
    fn drop(&mut self) {
        if !P::ROWS_LENT_BY_SET {
            return;
        }
        let (decl, undecl) = (self.decl_rows(), self.undecl_rows());
        // SAFETY: each lend is the one the pair lends its list, and neither list is reached after
        // the pair's drop.
        unsafe {
            self.on_decl.drop_lent_rows(decl);
            self.on_undecl.drop_lent_rows(undecl);
        }
    }
}

impl<D: DeclSink, U: UndeclSink, P: Storage> DeclObserverPair<D, U, P> {
    /// What the pair lends its declaration observers' list its rows by.
    fn decl_rows(&self) -> P::Lend<VecRows<KeyedSink<D>, { caps::MAX_DECL_OBSERVERS }>> {
        P::lend_field(
            self.rows,
            core::mem::offset_of!(DeclObserverRows<D, U>, on_decl),
        )
    }

    /// What the pair lends its undeclaration observers' list its rows by.
    fn undecl_rows(&self) -> P::Lend<VecRows<KeyedSink<U>, { caps::MAX_DECL_OBSERVERS }>> {
        P::lend_field(
            self.rows,
            core::mem::offset_of!(DeclObserverRows<D, U>, on_undecl),
        )
    }

    /// Hold each list to the `MAX_DECL_OBSERVERS` its creator resolved: an install that would
    /// leave more observers in its list than `quota` admits is refused
    /// ([`RegisterError::TableFull`]), and the observers already in are kept, as a lowered soft
    /// limit keeps what it holds.
    pub fn limit_to(&mut self, quota: crate::limits::MaxDeclObserversHeld) {
        self.quota = quota;
    }

    /// Install a declaration observer. Fallible on every backing
    /// ([`RegisterError::TableFull`] past the stated quota, and past
    /// [`caps::MAX_DECL_OBSERVERS`] on the no-alloc backing). Duplicate
    /// sinks are allowed; fired in registration order. R311lb — returns
    /// the pair-local observer id for [`uninstall_decl`](Self::uninstall_decl);
    /// the id is consumed only on a successful install.
    pub fn install_decl(&mut self, sink: D) -> Result<u64, RegisterError> {
        if !self
            .quota
            .admits_in::<P>(self.on_decl.len().saturating_add(1))
        {
            return Err(RegisterError::TableFull);
        }
        let id = self.next_id;
        let rows = self.decl_rows();
        self.on_decl
            .lent(rows)
            .push(KeyedSink { id, sink })
            .map_err(|_| RegisterError::TableFull)?;
        self.next_id = self.next_id.wrapping_add(1);
        Ok(id)
    }

    /// Install an undeclaration observer. Same contract as
    /// [`install_decl`](Self::install_decl); the returned id feeds
    /// [`uninstall_undecl`](Self::uninstall_undecl).
    pub fn install_undecl(&mut self, sink: U) -> Result<u64, RegisterError> {
        if !self
            .quota
            .admits_in::<P>(self.on_undecl.len().saturating_add(1))
        {
            return Err(RegisterError::TableFull);
        }
        let id = self.next_id;
        let rows = self.undecl_rows();
        self.on_undecl
            .lent(rows)
            .push(KeyedSink { id, sink })
            .map_err(|_| RegisterError::TableFull)?;
        self.next_id = self.next_id.wrapping_add(1);
        Ok(id)
    }

    /// R311lb — remove the declaration observer keyed by `id`,
    /// preserving registration order for the survivors. Returns whether
    /// one was removed (`false` = unknown or already-removed id; double
    /// removal is a no-op, mirroring the matching plane's
    /// `MatchingWatchList::unregister`).
    pub fn uninstall_decl(&mut self, id: u64) -> bool {
        let before = self.on_decl.len();
        let rows = self.decl_rows();
        self.on_decl.lent(rows).retain(|k| k.id != id);
        self.on_decl.len() != before
    }

    /// R311lb — remove the undeclaration observer keyed by `id`. Same
    /// contract as [`uninstall_decl`](Self::uninstall_decl).
    pub fn uninstall_undecl(&mut self, id: u64) -> bool {
        let before = self.on_undecl.len();
        let rows = self.undecl_rows();
        self.on_undecl.lent(rows).retain(|k| k.id != id);
        self.on_undecl.len() != before
    }

    /// Number of installed declaration observers.
    pub fn decl_len(&self) -> usize {
        self.on_decl.len()
    }

    /// Number of installed undeclaration observers.
    pub fn undecl_len(&self) -> usize {
        self.on_undecl.len()
    }

    /// No-heap declaration fire: hand each declaration observer the
    /// borrowed [`DeclView`]. Returns the count fired.
    pub fn fire_declared(&mut self, view: &dyn DeclView) -> usize {
        if !D::OBSERVES {
            return 0;
        }
        let mut fired: usize = 0;
        let rows = self.decl_rows();
        for keyed in self.on_decl.lent(rows).as_mut_slice() {
            keyed.sink.on_declared(view);
            fired = fired.saturating_add(1);
        }
        fired
    }

    /// Tell each declaration observer of a declaration the table refused
    /// ([`DeclSink::on_refused`]).
    #[cfg(all(feature = "codec-declare", feature = "storage-profile"))]
    pub(crate) fn fire_refused(&mut self, keyexpr: Option<&str>) {
        if D::OBSERVES {
            let rows = self.decl_rows();
            for keyed in self.on_decl.lent(rows).as_mut_slice() {
                keyed.sink.on_refused(keyexpr);
            }
        }
    }

    /// No-heap undeclaration fire: hand each undeclaration observer the
    /// bare `id`. Returns the count fired.
    pub fn fire_undeclared(&mut self, id: u64) -> usize {
        if !U::OBSERVES {
            return 0;
        }
        let mut fired: usize = 0;
        let rows = self.undecl_rows();
        for keyed in self.on_undecl.lent(rows).as_mut_slice() {
            keyed.sink.on_undeclared(id);
            fired = fired.saturating_add(1);
        }
        fired
    }

    /// No-heap undeclaration fire with the declaration retracted: hand each undeclaration
    /// observer the borrowed [`DeclView`] of the row its table let go of
    /// ([`UndeclSink::on_undeclared_of`]). Returns the count fired.
    pub fn fire_undeclared_of(&mut self, view: &dyn DeclView) -> usize {
        if !U::OBSERVES {
            return 0;
        }
        let mut fired: usize = 0;
        let rows = self.undecl_rows();
        for keyed in self.on_undecl.lent(rows).as_mut_slice() {
            keyed.sink.on_undeclared_of(view);
            fired = fired.saturating_add(1);
        }
        fired
    }
}

/// Heap declaration-closure type backing [`BoxedDeclSink`]. Factored to a
/// `type` per `clippy::type_complexity` — the nested `&dyn DeclView`
/// trait object pushes the inline `Box<dyn FnMut(...)>` over the
/// complexity threshold.
#[cfg(feature = "alloc")]
type BoxedDeclFn = Box<dyn FnMut(&dyn DeclView) + Send + 'static>;

/// AP / `alloc`-profile adapter wrapping a declaration closure on the
/// heap, type-erasing it so a registry stores a homogeneous observer
/// list (the dynamic-opt-in side). No MCU counterpart — the no-heap
/// profile uses a consumer-supplied closed `enum` instead.
#[cfg(feature = "alloc")]
pub struct BoxedDeclSink {
    inner: BoxedDeclFn,
}

#[cfg(feature = "alloc")]
impl BoxedDeclSink {
    /// Wrap a capturing declaration observer as a heap-stored sink.
    pub fn new(callback: impl FnMut(&dyn DeclView) + Send + 'static) -> Self {
        Self {
            inner: Box::new(callback),
        }
    }
}

#[cfg(feature = "alloc")]
impl DeclSink for BoxedDeclSink {
    type Own = ();

    fn on_declared(&mut self, decl: &dyn DeclView) {
        (self.inner)(decl)
    }
}

/// Heap undeclaration-closure type backing [`BoxedUndeclSink`]: handed the declaration
/// retracted, whose key is empty where the registry keeps none.
#[cfg(feature = "alloc")]
type BoxedUndeclFn = Box<dyn FnMut(&dyn DeclView) + Send + 'static>;

/// AP / `alloc`-profile adapter wrapping an undeclaration closure on the
/// heap. No MCU counterpart — the no-heap profile uses a consumer-
/// supplied closed `enum` instead.
#[cfg(feature = "alloc")]
pub struct BoxedUndeclSink {
    inner: BoxedUndeclFn,
}

#[cfg(feature = "alloc")]
impl BoxedUndeclSink {
    /// Wrap a capturing undeclaration observer as a heap-stored sink.
    pub fn new(mut callback: impl FnMut(u64) + Send + 'static) -> Self {
        Self::of_view(move |undecl| callback(undecl.id()))
    }

    /// Wrap an undeclaration observer handed the declaration retracted
    /// ([`UndeclSink::on_undeclared_of`]): its id, and the key it was declared on, empty where
    /// the registry keeps no row of it.
    pub fn of_view(callback: impl FnMut(&dyn DeclView) + Send + 'static) -> Self {
        Self {
            inner: Box::new(callback),
        }
    }
}

#[cfg(feature = "alloc")]
impl UndeclSink for BoxedUndeclSink {
    fn on_undeclared(&mut self, id: u64) {
        (self.inner)(&BorrowedDecl {
            id,
            keyexpr: "",
            held: None,
        })
    }

    fn on_undeclared_of(&mut self, undecl: &dyn DeclView) {
        (self.inner)(undecl)
    }
}

/// The observers told that the peer ended its initial declarations (`declarations-synced-event`):
/// the `DeclareFinal` of the initial interest has arrived, so the declarations observed so far are
/// all the peer held when this session was established and the ones after are live.
///
/// It is not a [`DeclSink`] or an [`UndeclSink`]: those say what one entity did, and this says a
/// fact of the peer as a whole, which holds for subscribers, queryables and tokens alike (one
/// wire message ends the burst of all three). Observers are id-keyed like the pair's, so a
/// listener handle removes its own on undeclare. Heap closures only: a node with no heap holds
/// no listener to tell.
#[cfg(feature = "declarations-synced-event")]
#[derive(Default)]
pub struct SyncedSinks {
    next_id: u64,
    sinks: alloc::vec::Vec<(u64, Box<dyn FnMut() + Send + 'static>)>,
}

#[cfg(feature = "declarations-synced-event")]
impl SyncedSinks {
    /// No observer.
    pub fn new() -> Self {
        Self::default()
    }

    /// Install an observer; the id removes it again.
    pub fn install(&mut self, sink: impl FnMut() + Send + 'static) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.sinks.push((id, Box::new(sink)));
        id
    }

    /// Remove the observer `id`. `false` when there is none, as when it was removed already.
    pub fn uninstall(&mut self, id: u64) -> bool {
        let before = self.sinks.len();
        self.sinks.retain(|(held, _)| *held != id);
        self.sinks.len() != before
    }

    /// Tell every observer, in the order they were installed.
    pub fn fire(&mut self) {
        for (_, sink) in &mut self.sinks {
            sink();
        }
    }

    /// How many observers are installed.
    pub fn len(&self) -> usize {
        self.sinks.len()
    }

    /// Whether none is installed.
    pub fn is_empty(&self) -> bool {
        self.sinks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // No-heap concrete sinks: the shape an MCU consumer `enum` variant
    // takes. Read the declaration through `DeclView` / observe the
    // undeclare id with no `Box`, so they compile + run on both the
    // `alloc` and no-`alloc` profiles.
    #[derive(Default)]
    struct CountingDeclSink {
        decls: u32,
        last_id: u64,
        last_key_len: usize,
    }

    impl DeclSink for CountingDeclSink {
        type Own = ();

        fn on_declared(&mut self, decl: &dyn DeclView) {
            self.decls += 1;
            self.last_id = decl.id();
            self.last_key_len = decl.keyexpr().len();
        }
    }

    #[derive(Default)]
    struct CountingUndeclSink {
        undecls: u32,
        last_id: u64,
    }

    impl UndeclSink for CountingUndeclSink {
        fn on_undeclared(&mut self, id: u64) {
            self.undecls += 1;
            self.last_id = id;
        }
    }

    #[test]
    fn concrete_decl_sink_reads_through_view_contract() {
        let mut sink = CountingDeclSink::default();
        sink.on_declared(&BorrowedDecl {
            id: 7,
            keyexpr: "home/temp",
            held: None,
        });
        assert_eq!(sink.decls, 1);
        assert_eq!(sink.last_id, 7);
        assert_eq!(sink.last_key_len, 9);
    }

    #[test]
    fn concrete_undecl_sink_observes_scalar_id() {
        let mut sink = CountingUndeclSink::default();
        sink.on_undeclared(42);
        assert_eq!(sink.undecls, 1);
        assert_eq!(sink.last_id, 42);
    }

    /// R311gb (Track 2) — direct exercise of the extracted
    /// [`DeclObserverPair`] SSOT with concrete (no-`Box`) sinks: install
    /// two declaration observers + one undeclaration observer, then fire
    /// both no-heap fan-outs and confirm registration-order delivery +
    /// the returned fired-counts. This is the component the three
    /// `DeclSink` registries now compose, so one test covers all three.
    #[test]
    fn observer_pair_installs_and_fires_concrete_sinks() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        struct CountDecl(Arc<AtomicUsize>);
        impl DeclSink for CountDecl {
            type Own = ();

            fn on_declared(&mut self, _d: &dyn DeclView) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        struct CountUndecl(Arc<AtomicUsize>);
        impl UndeclSink for CountUndecl {
            fn on_undeclared(&mut self, _id: u64) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let dcount = Arc::new(AtomicUsize::new(0));
        let ucount = Arc::new(AtomicUsize::new(0));
        let mut pair: DeclObserverPair<CountDecl, CountUndecl> = DeclObserverPair::new();
        pair.install_decl(CountDecl(dcount.clone())).unwrap();
        pair.install_decl(CountDecl(dcount.clone())).unwrap();
        pair.install_undecl(CountUndecl(ucount.clone())).unwrap();
        assert_eq!(pair.decl_len(), 2);
        assert_eq!(pair.undecl_len(), 1);

        let fired = pair.fire_declared(&BorrowedDecl {
            id: 9,
            keyexpr: "k",
            held: None,
        });
        assert_eq!(fired, 2, "both declaration observers fire");
        assert_eq!(dcount.load(Ordering::SeqCst), 2);

        let ufired = pair.fire_undeclared(9);
        assert_eq!(ufired, 1);
        assert_eq!(ucount.load(Ordering::SeqCst), 1);
    }

    /// R311lb — id-keyed removal: `install_*` hands back a pair-local
    /// id, `uninstall_*` removes exactly that observer (survivors keep
    /// firing in registration order), double removal reports `false`,
    /// and the decl / undecl id spaces share one counter so ids never
    /// collide across the two lists.
    #[test]
    fn observer_pair_uninstalls_by_id() {
        use core::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        struct CountDecl(Arc<AtomicUsize>);
        impl DeclSink for CountDecl {
            type Own = ();

            fn on_declared(&mut self, _d: &dyn DeclView) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        struct CountUndecl(Arc<AtomicUsize>);
        impl UndeclSink for CountUndecl {
            fn on_undeclared(&mut self, _id: u64) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }

        let first = Arc::new(AtomicUsize::new(0));
        let second = Arc::new(AtomicUsize::new(0));
        let ucount = Arc::new(AtomicUsize::new(0));
        let mut pair: DeclObserverPair<CountDecl, CountUndecl> = DeclObserverPair::new();
        let d0 = pair.install_decl(CountDecl(first.clone())).unwrap();
        let d1 = pair.install_decl(CountDecl(second.clone())).unwrap();
        let u0 = pair.install_undecl(CountUndecl(ucount.clone())).unwrap();
        assert_ne!(d0, d1, "decl ids are distinct");
        assert_ne!(d1, u0, "decl/undecl ids share one counter");

        assert!(pair.uninstall_decl(d0), "known id removes");
        assert!(!pair.uninstall_decl(d0), "double removal reports false");
        assert_eq!(pair.decl_len(), 1);

        let view = BorrowedDecl {
            id: 3,
            keyexpr: "k",
            held: None,
        };
        assert_eq!(pair.fire_declared(&view), 1, "survivor still fires");
        assert_eq!(first.load(Ordering::SeqCst), 0, "removed observer silent");
        assert_eq!(second.load(Ordering::SeqCst), 1);

        // An undecl id is not removable through the decl list (and vice
        // versa) — the lists are keyed independently.
        assert!(!pair.uninstall_decl(u0));
        assert!(pair.uninstall_undecl(u0));
        assert_eq!(pair.undecl_len(), 0);
        assert_eq!(pair.fire_undeclared(3), 0);
        assert_eq!(ucount.load(Ordering::SeqCst), 0);
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn boxed_decl_sink_dispatches_to_captured_closure() {
        use std::string::{String, ToString};
        use std::sync::{Arc, Mutex};
        use std::vec::Vec;

        let seen: Arc<Mutex<Vec<(u64, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = Arc::clone(&seen);
        let mut sink = BoxedDeclSink::new(move |decl: &dyn DeclView| {
            seen_cb
                .lock()
                .unwrap()
                .push((decl.id(), decl.keyexpr().to_string()));
        });

        sink.on_declared(&BorrowedDecl {
            id: 1,
            keyexpr: "a/b",
            held: None,
        });
        sink.on_declared(&BorrowedDecl {
            id: 2,
            keyexpr: "c/d",
            held: None,
        });

        let got = seen.lock().unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], (1, "a/b".to_string()));
        assert_eq!(got[1], (2, "c/d".to_string()));
    }

    #[cfg(feature = "alloc")]
    #[test]
    fn boxed_undecl_sink_dispatches_to_captured_closure() {
        use std::sync::{Arc, Mutex};
        use std::vec::Vec;

        let seen: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_cb = Arc::clone(&seen);
        let mut sink = BoxedUndeclSink::new(move |id: u64| {
            seen_cb.lock().unwrap().push(id);
        });

        sink.on_undeclared(10);
        sink.on_undeclared(20);

        assert_eq!(*seen.lock().unwrap(), std::vec![10, 20]);
    }

    #[cfg(feature = "declarations-synced-event")]
    #[test]
    fn synced_sinks_tell_each_observer_in_install_order_and_forget_a_removed_one() {
        use std::sync::{Arc, Mutex};
        use std::vec::Vec;

        let told: Arc<Mutex<Vec<&'static str>>> = Arc::new(Mutex::new(Vec::new()));
        let mut sinks = SyncedSinks::new();
        assert!(sinks.is_empty());
        let (a, b) = (Arc::clone(&told), Arc::clone(&told));
        let first = sinks.install(move || a.lock().unwrap().push("first"));
        let second = sinks.install(move || b.lock().unwrap().push("second"));
        assert_ne!(first, second, "each observer has an id of its own");

        sinks.fire();
        assert_eq!(*told.lock().unwrap(), ["first", "second"]);

        assert!(sinks.uninstall(first), "removed once");
        assert!(!sinks.uninstall(first), "and not twice");
        sinks.fire();
        assert_eq!(
            *told.lock().unwrap(),
            ["first", "second", "second"],
            "the removed observer is told no more, the other still is"
        );
        assert_eq!(sinks.len(), 1);
    }

    /// A pair lent from an arena through its description holds the rows its open lent each list
    /// and refuses one more, whatever the build's ceiling, with the observers in kept; the arena
    /// takes the lines summed, and one without the room for both lists refuses the pair. Turned
    /// red by a line lent the build's ceiling and not the watchers' count, or by one list.
    #[test]
    fn a_lent_pair_refuses_an_observer_past_its_rows() {
        use crate::bounded::{
            lend_seqs, seq_bytes, Arena, LendRefused, Lent, RowCount, RowCounts, TableLender,
        };
        /// Memory an arena may start on: aligned as its spans are.
        #[derive(Clone, Copy)]
        #[repr(C, align(16))]
        struct Block([u8; 16]);

        fn arena_over(memory: &mut [Block], bytes: usize) -> Arena {
            assert!(bytes <= core::mem::size_of_val(memory));
            // SAFETY: the blocks are aligned to `ARENA_ALIGN`, hold `bytes`, and outlive every
            // table the arena lends in this test.
            unsafe {
                Arena::over(
                    core::ptr::NonNull::new(memory.as_mut_ptr().cast::<u8>())
                        .expect("a vector's data"),
                    bytes,
                )
            }
        }

        type Pair = DeclObserverPair<CountingDeclSink, CountingUndeclSink, Lent>;
        /// Lend `pair` its lists from `arena` through its description, `counts` stating them.
        fn lend(pair: &mut Pair, arena: &mut Arena, counts: &RowCounts) -> Result<(), LendRefused> {
            let mut lend = TableLender::new(arena);
            // SAFETY: the lines are the pair's own description, from its start: each names a list
            // of `pair`, which holds no observer, and states its rows' bytes; nothing else reaches
            // `pair` during the call.
            unsafe {
                lend_seqs(
                    core::ptr::NonNull::from(pair).cast::<u8>(),
                    Pair::places(0).seq_lines(),
                    counts,
                    &mut lend,
                );
            }
            lend.finish()
        }
        let rows = caps::MAX_DECL_OBSERVERS.min(2);
        let counts = RowCounts::NONE.with(RowCount::DeclWatchers, rows);
        let bytes =
            seq_bytes(Pair::places(0).seq_lines(), &counts).expect("within the address space");
        assert_eq!(
            Some(bytes),
            Arena::table_bytes::<KeyedSink<CountingDeclSink>>(rows)
                .zip(Arena::table_bytes::<KeyedSink<CountingUndeclSink>>(rows))
                .map(|(on_decl, on_undecl)| on_decl + on_undecl),
            "each list a span of the watchers' rows"
        );
        let mut memory = std::vec![Block([0; 16]); bytes / 16 + 1];
        let mut arena = arena_over(&mut memory, bytes);
        let mut pair = Pair::default();
        lend(&mut pair, &mut arena, &counts).expect("the arena holds both lists");
        assert_eq!(arena.high_water(), bytes, "both lists, and no more");
        for _ in 0..rows {
            pair.install_decl(CountingDeclSink::default())
                .expect("within the rows");
            pair.install_undecl(CountingUndeclSink::default())
                .expect("within the rows");
        }
        assert!(
            pair.install_decl(CountingDeclSink::default()).is_err(),
            "a declaration observer past the rows"
        );
        assert!(
            pair.install_undecl(CountingUndeclSink::default()).is_err(),
            "an undeclaration observer past the rows"
        );
        assert_eq!((pair.decl_len(), pair.undecl_len()), (rows, rows));

        let mut other = std::vec![Block([0; 16]); bytes / 16 + 1];
        let mut short = arena_over(&mut other, bytes - 1);
        assert!(
            lend(&mut Pair::default(), &mut short, &counts).is_err(),
            "an arena one byte short holds no pair"
        );
    }

    /// A sink of both kinds that counts how many of it were dropped.
    struct Dropped(std::rc::Rc<core::cell::Cell<usize>>);

    impl DeclSink for Dropped {
        type Own = ();

        fn on_declared(&mut self, _decl: &dyn DeclView) {}
    }

    impl UndeclSink for Dropped {
        fn on_undeclared(&mut self, _id: u64) {}
    }

    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    /// A pair of the region policy in a zeroed block reached through its pointer alone, its rows
    /// laid out apart by its description, as a region lays them out.
    #[repr(C)]
    struct OnePair<D: DeclSink, U: UndeclSink> {
        pair: DeclObserverPair<D, U, crate::bounded::Region>,
    }

    impl<D: DeclSink, U: UndeclSink> OnePair<D, U> {
        /// A zeroed block of one, its pair not yet lent its rows.
        fn zeroed() -> core::ptr::NonNull<Self> {
            // SAFETY: the layout is of a type of some bytes.
            let block = unsafe { std::alloc::alloc_zeroed(std::alloc::Layout::new::<Self>()) };
            core::ptr::NonNull::new(block.cast::<Self>()).expect("the test allocator answers")
        }

        /// Lend the pair of the block at `at` its rows by one walk of its description, the rows in
        /// a block of their own, which outlives the pair (dropped after [`Self::free`]).
        ///
        /// # Safety
        /// `at` is a block of `Self::zeroed` that nothing else reaches.
        unsafe fn lend(at: core::ptr::NonNull<Self>) -> crate::bounded::TestRows {
            let lines = DeclObserverPair::<D, U, crate::bounded::Region>::places(
                core::mem::offset_of!(Self, pair),
            );
            // SAFETY: the caller's contract: the lines are the pair's, which holds no value.
            unsafe { crate::bounded::TestRows::lend(at.cast::<u8>(), lines.seq_lines()) }
        }

        /// The first row of each list of the pair of the block at `at` in `rows`, read from the
        /// spans its description's walk wrote: its lines are its handle, its declaration
        /// observers' and its undeclaration observers'.
        fn rows(
            at: core::ptr::NonNull<Self>,
            rows: &crate::bounded::TestRows,
        ) -> (*const KeyedSink<D>, *const KeyedSink<U>) {
            let lines = DeclObserverPair::<D, U, crate::bounded::Region>::places(
                core::mem::offset_of!(Self, pair),
            );
            let lines = lines.seq_lines();
            // SAFETY: the walk wrote each column's span in the block, which nothing writes during
            // the read.
            unsafe {
                (
                    rows.column(at.cast::<u8>(), &lines[1])
                        .as_ptr()
                        .cast_const()
                        .cast(),
                    rows.column(at.cast::<u8>(), &lines[2])
                        .as_ptr()
                        .cast_const()
                        .cast(),
                )
            }
        }

        /// The pair of the block at `at`, referenced alone: never its rows.
        ///
        /// # Safety
        /// `at` is a block of `Self::zeroed`, and no other reference to its pair stands.
        unsafe fn pair<'a>(
            at: core::ptr::NonNull<Self>,
        ) -> &'a mut DeclObserverPair<D, U, crate::bounded::Region> {
            // SAFETY: the caller's contract; every field of a zeroed pair is empty (`ZeroEmpty`).
            unsafe { &mut *core::ptr::addr_of_mut!((*at.as_ptr()).pair) }
        }

        /// Drop the pair of the block at `at` in place and give the block back.
        ///
        /// # Safety
        /// `at` is a block of `Self::zeroed` that nothing reaches after.
        unsafe fn free(at: core::ptr::NonNull<Self>) {
            // SAFETY: the caller's contract: the pair is dropped once, dropping what its rows hold,
            // and the block goes back with the layout it was given with.
            unsafe {
                core::ptr::drop_in_place(core::ptr::addr_of_mut!((*at.as_ptr()).pair));
                std::alloc::dealloc(at.as_ptr().cast::<u8>(), std::alloc::Layout::new::<Self>());
            }
        }
    }

    /// A pair of the region policy of all zero bytes holds no observer and admits none by its zero
    /// quota, where the build keeps the quota's value open (one it fixes is in no byte, and a pair
    /// that has no rows yet is not asked); lent its rows and held to the build's quota, it takes the build's observers in each list, each in its
    /// own list's rows, refuses one more, and its drop drops each observer it holds once. Turned
    /// red by a pair that lends one list the other's rows, by a zero quota that admits an observer,
    /// or by a drop that leaves an observer in the rows or drops one twice.
    #[test]
    fn a_region_pair_of_zero_bytes_lent_its_rows_holds_the_builds_observers() {
        use crate::limit_binding::LimitSpec;
        let dropped = std::rc::Rc::new(core::cell::Cell::new(0));
        let sink = || Dropped(std::rc::Rc::clone(&dropped));
        let one = OnePair::<Dropped, Dropped>::zeroed();
        // SAFETY: the block is this test's alone, and each reference to the pair ends before the
        // next is made.
        let pair = unsafe { OnePair::pair(one) };
        assert_eq!((pair.decl_len(), pair.undecl_len()), (0, 0));
        let mut gone = 0;
        if !crate::limits::MaxDeclObservers::DOMAIN.is_singleton() {
            assert!(
                pair.install_decl(sink()).is_err(),
                "a pair of zero bytes admits nothing"
            );
            gone = 1;
        }
        assert_eq!(
            dropped.get(),
            gone,
            "the refused observer is handed back and dropped"
        );
        // SAFETY: as above.
        let rows = unsafe { OnePair::lend(one) };
        // SAFETY: as above.
        let pair = unsafe { OnePair::pair(one) };
        pair.limit_to(crate::limits::SessionLimits::BUILD.max_decl_observers_held());
        let held = caps::MAX_DECL_OBSERVERS;
        for _ in 0..held {
            pair.install_decl(sink()).expect("within the rows");
            pair.install_undecl(sink()).expect("within the rows");
        }
        assert!(pair.install_decl(sink()).is_err());
        assert!(pair.install_undecl(sink()).is_err());
        gone += 2;
        assert_eq!((pair.decl_len(), pair.undecl_len()), (held, held));
        assert_eq!(
            dropped.get(),
            gone,
            "each refused observer dropped, no held one"
        );
        // Each list's rows hold its observers, read through the rows' pointer: the declaration
        // observers took the even ids, the undeclaration ones the odd.
        let (decls, undecls) = OnePair::rows(one, &rows);
        for at in 0..held {
            // SAFETY: the first `held` rows of each list hold an observer, which nothing changes
            // during the read.
            let (decl, undecl) = unsafe { ((*decls.add(at)).id, (*undecls.add(at)).id) };
            assert_eq!((decl, undecl), (2 * at as u64, 2 * at as u64 + 1));
        }
        // SAFETY: as above.
        let pair = unsafe { OnePair::pair(one) };
        assert!(pair.uninstall_decl(0), "the first observer is held");
        assert_eq!(dropped.get(), gone + 1, "the observer taken out is dropped");
        // SAFETY: the block is reached by nothing after.
        unsafe { OnePair::free(one) };
        drop(rows);
        assert_eq!(
            dropped.get(),
            gone + 2 * held,
            "the pair's drop drops each observer it held once"
        );
    }

    /// A row of a pair of the region policy, reached through the block's pointer, still reads
    /// what the pair wrote there after the pair, referenced as `&mut`, took and told more
    /// observers through the rows it was lent: the rows lie apart from the pair, its lend reaches
    /// them from the block, and a row does not move while the pair changes. Turned red, under
    /// Miri, by a pair that reaches its rows through a reference to itself or to what holds them,
    /// whose writes end the block's pointer to the row.
    #[test]
    fn a_watchers_row_read_in_place_stands_while_its_pair_changes() {
        let one = OnePair::<CountingDeclSink, CountingUndeclSink>::zeroed();
        // SAFETY: the block is this test's alone; each reference to the pair ends before the
        // next is made, and none to its rows is made.
        let rows = unsafe { OnePair::lend(one) };
        // SAFETY: as above.
        let pair = unsafe { OnePair::pair(one) };
        pair.limit_to(crate::limits::SessionLimits::BUILD.max_decl_observers_held());
        let first = pair
            .install_decl(CountingDeclSink::default())
            .expect("within the rows");
        // The place of the first declaration observer's row, its provenance the rows' block's: no
        // reference to the pair or to its rows is made of it.
        let row = OnePair::rows(one, &rows).0;
        // SAFETY: as above.
        let pair = unsafe { OnePair::pair(one) };
        pair.install_undecl(CountingUndeclSink::default())
            .expect("within the rows");
        if caps::MAX_DECL_OBSERVERS > 1 {
            pair.install_decl(CountingDeclSink::default())
                .expect("within the rows");
        }
        let view = BorrowedDecl {
            id: 7,
            keyexpr: "demo/k",
            held: None,
        };
        assert_eq!(pair.fire_declared(&view), caps::MAX_DECL_OBSERVERS.min(2));
        assert_eq!(pair.fire_undeclared(7), 1);
        // SAFETY: the row holds the first observer, which the pair does not change during the
        // read.
        let (id, decls, last_id) = unsafe { ((*row).id, (*row).sink.decls, (*row).sink.last_id) };
        assert_eq!((id, decls, last_id), (first, 1, 7));
        // SAFETY: the block is reached by nothing after.
        unsafe { OnePair::free(one) };
        drop(rows);
    }
}
