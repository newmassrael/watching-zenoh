// SCE-GENERATED — DO NOT EDIT
// source-hash: dcc4cd288387893cf04d0bec090ed50d0bba457bb51f1fea9a44516de42465f1
// source: session_seam.scxml
#![doc = "SCE-MAP: session_seam.scxml:35 :: _forge_body"]
// SCE-MAP: session_seam.scxml:35 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="seam")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use super::init_outcome;

/// The world below the seam `session_seam` (docs/adr/0170, D1 and D2): the calls an
/// implementation makes, each a precondition it keeps and a postcondition it may
/// assume. A deployment implements it by an adapter to its stack, below the seam.
pub trait SessionSeamWorld {
    /// The world call `open_regions`.
    fn open_regions(&mut self);

    /// The world call `open_established_gate`.
    fn open_established_gate(&mut self);

    /// The world call `close_established_gate`.
    fn close_established_gate(&mut self);

    /// The world call `bring_face_up`.
    fn bring_face_up(&mut self);

    /// The world call `take_face_down`.
    fn take_face_down(&mut self);

    /// The world call `run_group`.
    fn run_group(&mut self);

    /// The world call `seed_member`.
    fn seed_member(&mut self);

    /// The world call `tell_member_lost`.
    fn tell_member_lost(&mut self);

    /// The world call `return_pool_slots`.
    fn return_pool_slots(&mut self);
}

/// The operations of the seam `session_seam` (docs/adr/0170, D1 and D2), which an
/// implementation gives over any world `W`: generic over it, a body holds a
/// handle by its name alone. A body's fields are handles, `Option`s of handles,
/// fixed arrays of them and values of the abstract state's bounded types.
pub trait SessionSeam<W: SessionSeamWorld>: Sized {
    /// The initialisation: `Ok` with the implementation's state, whose abstraction is [`SessionSeamState::initial`], or the declared failure the world refused it with.
    ///
    /// Fails with `refused`, a declared failure the caller handles.
    fn init(world: &mut W) -> Result<Self, init_outcome::InitOutcome>;

    /// The operation `enable_rx_tx_regions`.
    fn enable_rx_tx_regions(&mut self, world: &mut W);

    /// The operation `record_established_at`.
    ///
    /// Requires `!established`.
    ///
    /// Ensures `established`.
    fn record_established_at(&mut self, world: &mut W);

    /// The operation `bring_up`.
    ///
    /// Requires `established`.
    ///
    /// Ensures `up`.
    fn bring_up(&mut self, world: &mut W);

    /// The operation `leave_established`.
    ///
    /// Ensures `!established && !up`.
    fn leave_established(&mut self, world: &mut W);

    /// The operation `free_pool_slots`.
    fn free_pool_slots(&mut self, world: &mut W);

    /// The operation `enter_running`.
    ///
    /// Ensures `running`.
    fn enter_running(&mut self, world: &mut W);

    /// The operation `init_rx_seq`.
    ///
    /// Ensures `member`.
    fn init_rx_seq(&mut self, world: &mut W);

    /// The operation `emit_peer_lost`.
    ///
    /// Requires `member`.
    ///
    /// Ensures `!member`.
    fn emit_peer_lost(&mut self, world: &mut W);
}

/// The abstract state of the seam `session_seam` (docs/adr/0170, D1), what its
/// contracts read of an implementation's state:
/// - `established`, `bool`, initially `false`.
/// - `up`, `bool`, initially `false`.
/// - `running`, `bool`, initially `false`.
/// - `member`, `bool`, initially `false`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSeamState {
    pub established: bool,
    pub up: bool,
    pub running: bool,
    pub member: bool,
}

impl SessionSeamState {
    /// The abstract state before the first operation, each field's `initial`.
    pub fn initial() -> Self {
        Self {
            established: false,
            up: false,
            running: false,
            member: false,
        }
    }
}

/// What an implementation of the seam `session_seam` gives its proof (docs/adr/0170,
/// D3): `abs`, the abstract state its own state stands for, and `inv`,
/// the representation invariant every state a run of it reaches keeps. Each reads
/// only fields of the production build.
pub trait SessionSeamAbstraction {
    /// `abs`: the abstract state this state stands for.
    fn abstract_state(&self) -> SessionSeamState;

    /// `inv`: whether this state is one a run of the implementation reaches;
    /// true, unless an implementation needs a stronger one.
    fn invariant(&self) -> bool {
        true
    }
}

/// A breach of the contract of the seam `session_seam` at a call (docs/adr/0170,
/// the amendment of order step 6, item 5), which the machine that made the call
/// raises as `error.seam.contract` or `error.seam.timeout`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionSeamFault {
    /// A clause of the operation `operation` that reads only its parameters and
    /// its result did not hold of the call: `clause` is the clause as the
    /// document writes it, after `requires` or `ensures`.
    Contract {
        operation: &'static str,
        clause: &'static str,
    },
    /// The operation `operation` returned `took_us` microseconds after it was
    /// called, later than the `within_us` its `<sce:returns within>` allows.
    Timeout {
        operation: &'static str,
        within_us: u64,
        took_us: u64,
    },
}

mod sce_sealed {
    /// What only [`super::SessionSeamCaller`] is, so that no other type answers
    /// [`super::SessionSeamCalls`].
    pub trait Sealed {}
}

/// The operations of the seam `session_seam` as a machine calls them
/// (docs/adr/0170, the amendment of order step 6, item 7): every operation, each
/// checked at the call by [`SessionSeamCaller`], its one implementation. An
/// operation's parameters and result are values; a handle is the world's, and
/// only a body's own code holds one.
pub trait SessionSeamCalls: sce_sealed::Sealed {
    /// The operation `enable_rx_tx_regions`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`SessionSeamFault`].
    fn enable_rx_tx_regions(&mut self) -> Result<(), SessionSeamFault>;

    /// The operation `record_established_at`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`SessionSeamFault`].
    fn record_established_at(&mut self) -> Result<(), SessionSeamFault>;

    /// The operation `bring_up`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`SessionSeamFault`].
    fn bring_up(&mut self) -> Result<(), SessionSeamFault>;

    /// The operation `leave_established`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`SessionSeamFault`].
    fn leave_established(&mut self) -> Result<(), SessionSeamFault>;

    /// The operation `free_pool_slots`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`SessionSeamFault`].
    fn free_pool_slots(&mut self) -> Result<(), SessionSeamFault>;

    /// The operation `enter_running`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`SessionSeamFault`].
    fn enter_running(&mut self) -> Result<(), SessionSeamFault>;

    /// The operation `init_rx_seq`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`SessionSeamFault`].
    fn init_rx_seq(&mut self) -> Result<(), SessionSeamFault>;

    /// The operation `emit_peer_lost`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`SessionSeamFault`].
    fn emit_peer_lost(&mut self) -> Result<(), SessionSeamFault>;
}

/// The checked caller of the seam `session_seam` (docs/adr/0170, the amendment
/// of order step 6, items 5 and 7): a body `T` over its world `W`, each call
/// timed by `clock`, the deployment's clock in microseconds. Before the body runs
/// it checks each precondition that reads only the parameters, and after, each
/// postcondition that reads only the parameters and the result, and the time
/// the call took against the operation's `<sce:returns within>`. A clause that
/// reads the abstract state or the world is the body's proof's (D4).
pub struct SessionSeamCaller<T, W, C> {
    body: T,
    world: W,
    clock: C,
}

impl<T, W, C> SessionSeamCaller<T, W, C>
where
    W: SessionSeamWorld,
    T: SessionSeam<W>,
    C: FnMut() -> u64,
{
    /// The caller of `body` over `world`, its calls timed by `clock`.
    pub fn new(body: T, world: W, clock: C) -> Self {
        Self { body, world, clock }
    }

    /// The body the caller calls.
    pub fn body(&self) -> &T {
        &self.body
    }

    /// The world the body calls.
    pub fn world(&self) -> &W {
        &self.world
    }

    /// The body, its world and the clock, given back.
    pub fn into_parts(self) -> (T, W, C) {
        (self.body, self.world, self.clock)
    }
}

impl<T, W, C> sce_sealed::Sealed for SessionSeamCaller<T, W, C>
where
    W: SessionSeamWorld,
    T: SessionSeam<W>,
    C: FnMut() -> u64,
{
}

#[allow(clippy::nonminimal_bool)]
impl<T, W, C> SessionSeamCalls for SessionSeamCaller<T, W, C>
where
    W: SessionSeamWorld,
    T: SessionSeam<W>,
    C: FnMut() -> u64,
{
    fn enable_rx_tx_regions(&mut self) -> Result<(), SessionSeamFault> {
        self.body.enable_rx_tx_regions(&mut self.world);
        Ok(())
    }

    fn record_established_at(&mut self) -> Result<(), SessionSeamFault> {
        self.body.record_established_at(&mut self.world);
        Ok(())
    }

    fn bring_up(&mut self) -> Result<(), SessionSeamFault> {
        self.body.bring_up(&mut self.world);
        Ok(())
    }

    fn leave_established(&mut self) -> Result<(), SessionSeamFault> {
        self.body.leave_established(&mut self.world);
        Ok(())
    }

    fn free_pool_slots(&mut self) -> Result<(), SessionSeamFault> {
        self.body.free_pool_slots(&mut self.world);
        Ok(())
    }

    fn enter_running(&mut self) -> Result<(), SessionSeamFault> {
        self.body.enter_running(&mut self.world);
        Ok(())
    }

    fn init_rx_seq(&mut self) -> Result<(), SessionSeamFault> {
        self.body.init_rx_seq(&mut self.world);
        Ok(())
    }

    fn emit_peer_lost(&mut self) -> Result<(), SessionSeamFault> {
        self.body.emit_peer_lost(&mut self.world);
        Ok(())
    }
}
