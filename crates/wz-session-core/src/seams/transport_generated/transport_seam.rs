// SCE-GENERATED — DO NOT EDIT
// source-hash: 086c37774b6993161b7e2514b8e79392667c22bf9381dfd26e5a951b7bc7493b
// source: transport_seam.scxml
#![doc = "SCE-MAP: transport_seam.scxml:73 :: _forge_body"]
// SCE-MAP: transport_seam.scxml:73 :: _forge_body

// SCE Forge: Auto-generated from Extended SCXML (sce:kind="seam")
// Runtime: none
// Do not edit — regenerate from the source SCXML file.

use super::init_outcome;
use super::tx_result;

/// A byte string of at most 2048 bytes, held in place: every `bytes[2048]` of the seam.
pub type TransportSeamBytes2048 =
    ::sce_portable_bytes::SceBytes<2048, ::sce_portable_bytes::Inline>;

/// The world below the seam `transport_seam` (docs/adr/0170, D1 and D2): the calls an
/// implementation makes, each a precondition it keeps and a postcondition it may
/// assume. A deployment implements it by an adapter to its stack, below the seam.
///
/// The world state its contracts read:
/// - `encoded`, `bytes[frame_max=2048]`, initially empty.
/// - `encoded_mid`, `uint8`, initially `0`.
/// - `encoded_ack`, `bool`, initially `false`.
/// - `encoded_reason`, `uint8`, initially `0`.
pub trait TransportSeamWorld {
    /// The world call `encode`.
    ///
    /// Requires `mid === 1 || mid === 2 || ((mid === 4 || mid === 7) && !ack)`.
    ///
    /// Ensures `encoded === result && encoded_mid === mid && encoded_ack === ack`.
    fn encode(&mut self, mid: u8, ack: bool) -> TransportSeamBytes2048;

    /// The world call `encode_close`.
    ///
    /// Ensures `encoded === result && encoded_mid === 3 && !encoded_ack && encoded_reason === reason`.
    fn encode_close(&mut self, reason: u8) -> TransportSeamBytes2048;

    /// The world call `dial`.
    fn dial(&mut self);

    /// The world call `abandon_dial`.
    fn abandon_dial(&mut self);

    /// The world call `take`.
    fn take(&mut self);

    /// The world call `release`.
    fn release(&mut self);

    /// The world call `discard`.
    fn discard(&mut self);

    /// The world call `lose`.
    fn lose(&mut self);

    /// The world call `open_group`.
    fn open_group(&mut self);

    /// The world call `release_group`.
    fn release_group(&mut self);

    /// The world call `end`.
    fn end(&mut self);

    /// The seam `link_tx` below, imported as `link`: its checked caller, which the world holds by value.
    ///
    /// Each operation of it is a world call: its precondition the implementation keeps, its postcondition what the implementation may assume, and its abstract state and its world state are world state of this seam, which only its operations change.
    fn link(&mut self) -> &mut dyn super::link_tx::LinkTxCalls;
}

/// The operations of the seam `transport_seam` (docs/adr/0170, D1 and D2), which an
/// implementation gives over any world `W`: generic over it, a body holds a
/// handle by its name alone. A body's fields are handles, `Option`s of handles,
/// fixed arrays of them and values of the abstract state's bounded types.
pub trait TransportSeam<W: TransportSeamWorld>: Sized {
    /// The initialisation: `Ok` with the implementation's state, whose abstraction is [`TransportSeamState::initial`], or the declared failure the world refused it with.
    ///
    /// Fails with `refused`, a declared failure the caller handles.
    fn init(world: &mut W) -> Result<Self, init_outcome::InitOutcome>;

    /// The operation `send_init_syn`.
    ///
    /// Requires `open && world.link.open`.
    ///
    /// Ensures `result === tx_result.sent ? (world.link.world.sent === world.encoded && world.encoded_mid === 1 && !world.encoded_ack) : world.link.world.sent === old(world.link.world.sent)`.
    ///
    /// Fails with `dropped`, a declared failure the caller handles.
    fn send_init_syn(&mut self, world: &mut W) -> tx_result::TxResult;

    /// The operation `send_open_syn`.
    ///
    /// Requires `open && world.link.open`.
    ///
    /// Ensures `result === tx_result.sent ? (world.link.world.sent === world.encoded && world.encoded_mid === 2 && !world.encoded_ack) : world.link.world.sent === old(world.link.world.sent)`.
    ///
    /// Fails with `dropped`, a declared failure the caller handles.
    fn send_open_syn(&mut self, world: &mut W) -> tx_result::TxResult;

    /// The operation `send_init_ack_with_cookie`.
    ///
    /// Requires `open && world.link.open`.
    ///
    /// Ensures `result === tx_result.sent ? (world.link.world.sent === world.encoded && world.encoded_mid === 1 && world.encoded_ack) : world.link.world.sent === old(world.link.world.sent)`.
    ///
    /// Fails with `dropped`, a declared failure the caller handles.
    fn send_init_ack_with_cookie(&mut self, world: &mut W) -> tx_result::TxResult;

    /// The operation `send_open_ack`.
    ///
    /// Requires `open && world.link.open`.
    ///
    /// Ensures `result === tx_result.sent ? (world.link.world.sent === world.encoded && world.encoded_mid === 2 && world.encoded_ack) : world.link.world.sent === old(world.link.world.sent)`.
    ///
    /// Fails with `dropped`, a declared failure the caller handles.
    fn send_open_ack(&mut self, world: &mut W) -> tx_result::TxResult;

    /// The operation `send_keep_alive`.
    ///
    /// Requires `open && world.link.open`.
    ///
    /// Ensures `result === tx_result.sent ? (world.link.world.sent === world.encoded && world.encoded_mid === 4 && !world.encoded_ack) : world.link.world.sent === old(world.link.world.sent)`.
    ///
    /// Fails with `dropped`, a declared failure the caller handles.
    fn send_keep_alive(&mut self, world: &mut W) -> tx_result::TxResult;

    /// The operation `send_close_frame_with_reason`.
    ///
    /// Requires `open && world.link.open`.
    /// Requires `reason <= 7`.
    ///
    /// Ensures `result === tx_result.sent ? (world.link.world.sent === world.encoded && world.encoded_mid === 3 && !world.encoded_ack && world.encoded_reason === reason) : world.link.world.sent === old(world.link.world.sent)`.
    ///
    /// Fails with `dropped`, a declared failure the caller handles.
    fn send_close_frame_with_reason(&mut self, world: &mut W, reason: u8) -> tx_result::TxResult;

    /// The operation `send_join`.
    ///
    /// Requires `open && world.link.open`.
    ///
    /// Ensures `result === tx_result.sent ? (world.link.world.sent === world.encoded && world.encoded_mid === 7 && !world.encoded_ack) : world.link.world.sent === old(world.link.world.sent)`.
    ///
    /// Fails with `dropped`, a declared failure the caller handles.
    fn send_join(&mut self, world: &mut W) -> tx_result::TxResult;

    /// The operation `dial_endpoint`.
    ///
    /// Ensures `open`.
    fn dial_endpoint(&mut self, world: &mut W);

    /// The operation `take_link`.
    ///
    /// Ensures `open`.
    fn take_link(&mut self, world: &mut W);

    /// The operation `give_up_dial`.
    ///
    /// Ensures `!open`.
    fn give_up_dial(&mut self, world: &mut W);

    /// The operation `release_link`.
    ///
    /// Ensures `!open`.
    fn release_link(&mut self, world: &mut W);

    /// The operation `let_go`.
    ///
    /// Ensures `!open`.
    fn let_go(&mut self, world: &mut W);

    /// The operation `lose_link`.
    ///
    /// Ensures `!open`.
    fn lose_link(&mut self, world: &mut W);

    /// The operation `open_multicast_link`.
    ///
    /// Ensures `open`.
    fn open_multicast_link(&mut self, world: &mut W);

    /// The operation `release_multicast_link`.
    ///
    /// Ensures `!open`.
    fn release_multicast_link(&mut self, world: &mut W);

    /// The operation `end_session`.
    ///
    /// Ensures `!open`.
    fn end_session(&mut self, world: &mut W);
}

/// The abstract state of the seam `transport_seam` (docs/adr/0170, D1), what its
/// contracts read of an implementation's state:
/// - `open`, `bool`, initially `false`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportSeamState {
    pub open: bool,
}

impl TransportSeamState {
    /// The abstract state before the first operation, each field's `initial`.
    pub fn initial() -> Self {
        Self { open: false }
    }
}

/// What an implementation of the seam `transport_seam` gives its proof (docs/adr/0170,
/// D3): `abs`, the abstract state its own state stands for, and `inv`,
/// the representation invariant every state a run of it reaches keeps. Each reads
/// only fields of the production build.
pub trait TransportSeamAbstraction {
    /// `abs`: the abstract state this state stands for.
    fn abstract_state(&self) -> TransportSeamState;

    /// `inv`: whether this state is one a run of the implementation reaches;
    /// true, unless an implementation needs a stronger one.
    fn invariant(&self) -> bool {
        true
    }
}

/// A breach of the contract of the seam `transport_seam` at a call (docs/adr/0170,
/// the amendment of order step 6, item 5), which the machine that made the call
/// raises as `error.seam.contract` or `error.seam.timeout`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportSeamFault {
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
    /// What only [`super::TransportSeamCaller`] is, so that no other type answers
    /// [`super::TransportSeamCalls`].
    pub trait Sealed {}
}

/// The operations of the seam `transport_seam` as a machine calls them
/// (docs/adr/0170, the amendment of order step 6, item 7): every operation, each
/// checked at the call by [`TransportSeamCaller`], its one implementation. An
/// operation's parameters and result are values; a handle is the world's, and
/// only a body's own code holds one.
pub trait TransportSeamCalls: sce_sealed::Sealed {
    /// The operation `send_init_syn`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn send_init_syn(&mut self) -> Result<tx_result::TxResult, TransportSeamFault>;

    /// The operation `send_open_syn`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn send_open_syn(&mut self) -> Result<tx_result::TxResult, TransportSeamFault>;

    /// The operation `send_init_ack_with_cookie`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn send_init_ack_with_cookie(&mut self) -> Result<tx_result::TxResult, TransportSeamFault>;

    /// The operation `send_open_ack`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn send_open_ack(&mut self) -> Result<tx_result::TxResult, TransportSeamFault>;

    /// The operation `send_keep_alive`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn send_keep_alive(&mut self) -> Result<tx_result::TxResult, TransportSeamFault>;

    /// The operation `send_close_frame_with_reason`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn send_close_frame_with_reason(
        &mut self,
        reason: u8,
    ) -> Result<tx_result::TxResult, TransportSeamFault>;

    /// The operation `send_join`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn send_join(&mut self) -> Result<tx_result::TxResult, TransportSeamFault>;

    /// The operation `dial_endpoint`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn dial_endpoint(&mut self) -> Result<(), TransportSeamFault>;

    /// The operation `take_link`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn take_link(&mut self) -> Result<(), TransportSeamFault>;

    /// The operation `give_up_dial`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn give_up_dial(&mut self) -> Result<(), TransportSeamFault>;

    /// The operation `release_link`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn release_link(&mut self) -> Result<(), TransportSeamFault>;

    /// The operation `let_go`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn let_go(&mut self) -> Result<(), TransportSeamFault>;

    /// The operation `lose_link`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn lose_link(&mut self) -> Result<(), TransportSeamFault>;

    /// The operation `open_multicast_link`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn open_multicast_link(&mut self) -> Result<(), TransportSeamFault>;

    /// The operation `release_multicast_link`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn release_multicast_link(&mut self) -> Result<(), TransportSeamFault>;

    /// The operation `end_session`, checked at the call: a breach of a clause that reads only its parameters and its result is a [`TransportSeamFault`].
    fn end_session(&mut self) -> Result<(), TransportSeamFault>;
}

/// The checked caller of the seam `transport_seam` (docs/adr/0170, the amendment
/// of order step 6, items 5 and 7): a body `T` over its world `W`, each call
/// timed by `clock`, the deployment's clock in microseconds. Before the body runs
/// it checks each precondition that reads only the parameters, and after, each
/// postcondition that reads only the parameters and the result, and the time
/// the call took against the operation's `<sce:returns within>`. A clause that
/// reads the abstract state or the world is the body's proof's (D4).
pub struct TransportSeamCaller<T, W, C> {
    body: T,
    world: W,
    clock: C,
}

impl<T, W, C> TransportSeamCaller<T, W, C>
where
    W: TransportSeamWorld,
    T: TransportSeam<W>,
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

impl<T, W, C> sce_sealed::Sealed for TransportSeamCaller<T, W, C>
where
    W: TransportSeamWorld,
    T: TransportSeam<W>,
    C: FnMut() -> u64,
{
}

#[allow(clippy::nonminimal_bool)]
impl<T, W, C> TransportSeamCalls for TransportSeamCaller<T, W, C>
where
    W: TransportSeamWorld,
    T: TransportSeam<W>,
    C: FnMut() -> u64,
{
    fn send_init_syn(&mut self) -> Result<tx_result::TxResult, TransportSeamFault> {
        Ok(self.body.send_init_syn(&mut self.world))
    }

    fn send_open_syn(&mut self) -> Result<tx_result::TxResult, TransportSeamFault> {
        Ok(self.body.send_open_syn(&mut self.world))
    }

    fn send_init_ack_with_cookie(&mut self) -> Result<tx_result::TxResult, TransportSeamFault> {
        Ok(self.body.send_init_ack_with_cookie(&mut self.world))
    }

    fn send_open_ack(&mut self) -> Result<tx_result::TxResult, TransportSeamFault> {
        Ok(self.body.send_open_ack(&mut self.world))
    }

    fn send_keep_alive(&mut self) -> Result<tx_result::TxResult, TransportSeamFault> {
        Ok(self.body.send_keep_alive(&mut self.world))
    }

    fn send_close_frame_with_reason(
        &mut self,
        reason: u8,
    ) -> Result<tx_result::TxResult, TransportSeamFault> {
        if !((reason as i128) <= 7i128) {
            return Err(TransportSeamFault::Contract {
                operation: "send_close_frame_with_reason",
                clause: "requires reason <= 7",
            });
        }
        Ok(self
            .body
            .send_close_frame_with_reason(&mut self.world, reason))
    }

    fn send_join(&mut self) -> Result<tx_result::TxResult, TransportSeamFault> {
        Ok(self.body.send_join(&mut self.world))
    }

    fn dial_endpoint(&mut self) -> Result<(), TransportSeamFault> {
        self.body.dial_endpoint(&mut self.world);
        Ok(())
    }

    fn take_link(&mut self) -> Result<(), TransportSeamFault> {
        self.body.take_link(&mut self.world);
        Ok(())
    }

    fn give_up_dial(&mut self) -> Result<(), TransportSeamFault> {
        self.body.give_up_dial(&mut self.world);
        Ok(())
    }

    fn release_link(&mut self) -> Result<(), TransportSeamFault> {
        self.body.release_link(&mut self.world);
        Ok(())
    }

    fn let_go(&mut self) -> Result<(), TransportSeamFault> {
        self.body.let_go(&mut self.world);
        Ok(())
    }

    fn lose_link(&mut self) -> Result<(), TransportSeamFault> {
        self.body.lose_link(&mut self.world);
        Ok(())
    }

    fn open_multicast_link(&mut self) -> Result<(), TransportSeamFault> {
        self.body.open_multicast_link(&mut self.world);
        Ok(())
    }

    fn release_multicast_link(&mut self) -> Result<(), TransportSeamFault> {
        self.body.release_multicast_link(&mut self.world);
        Ok(())
    }

    fn end_session(&mut self) -> Result<(), TransportSeamFault> {
        self.body.end_session(&mut self.world);
        Ok(())
    }
}
