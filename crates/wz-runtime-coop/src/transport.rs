// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the transport reads of a group beside its faces ([`GroupRecord`]), the session's part in the
//! making of its links ([`LinkCalls`]), and the runtime's facts read as a session's refusals
//! (`wz_session_core::transport_refusal`): the endpoint a dial reached, a handshake's end. An
//! engine over the faces of [`crate::faces`] answers its program with those refusals, inside its
//! own refusal of an open where the open has reasons of its own (an identity, an arena).

use wz_session_core::link::BoxedLinkDriver;
use wz_session_core::policy::KeyWireForm;
use wz_session_core::response_sink::ResponseSink;
use wz_session_core::transport_refusal::{EndpointAt, Refusal};

use crate::faces::{DialEndpoint, FaceId, HandshakeEnd};
// A group's transport as a stack joined it, its two halves apart (`TransportState::open_group`).
#[cfg(feature = "group")]
pub use crate::group_transport::GroupHalves;
use crate::session_drive::{DynLink, LinkWait, SessionDatagramLink};
use crate::session_runtime::SessionHandle;
use crate::sync::LockKind;
use crate::ClockSource;

// The transport's state over the session's one reassembly Router, which the engine's builds keep.
// Documented in its own `//!`.
#[cfg(feature = "reassembly")]
mod state;
#[cfg(feature = "reassembly")]
pub use state::{
    ActionsCell, LinkOf, LinkRecordOf, OpenedAs, PlacedOf, PlacedWire, PumpPlace, RowLink,
    RowSession, RowSessionOf, StackLinkOf, TransportFaces, TransportRouter, TransportState,
    WireMaking,
};
#[cfg(all(feature = "reassembly", feature = "group"))]
pub use state::{GroupPlan, RowLend};

/// Bind the actions of the session at `at` to the kernel of the session at `face`, in the
/// place of the one they hold: the kernel of a face a second link to the face joins, so the
/// link's receive is admitted against the face's sequence numbers and its sends are numbered
/// and staged by them.
///
/// # Safety
/// `at` holds a whole cell and `face` a whole kernel, which stays where it lies until no
/// actions bound to it are left. Nothing reads the actions' handle on their kernel while it is
/// written: the caller holds every lock the actions are reached under. The kernel the actions
/// held before is the caller's to drop after ([`RowSession::drop_kernel`]), with no handle on it
/// left.
#[cfg(all(feature = "reassembly", feature = "transport-multilink"))]
pub unsafe fn bind_kernel<T: TransportFaces>(
    at: core::ptr::NonNull<RowSessionOf<T>>,
    face: core::ptr::NonNull<RowSessionOf<T>>,
) {
    // SAFETY: the caller's contract, which is the body's.
    unsafe { state::bind_kernel::<T>(at, face) }
}

/// The endpoint a dial reached or a link was taken on: one of the session's own to dial or to
/// listen on, by its row, which the open wrote in the config's order, or one named apart.
impl From<&DialEndpoint> for EndpointAt {
    fn from(endpoint: &DialEndpoint) -> Self {
        match *endpoint {
            DialEndpoint::Listed(row) => Self::Dial(row),
            #[cfg(feature = "listen")]
            DialEndpoint::Port(row) => Self::Listen(row),
            #[cfg(feature = "listen")]
            DialEndpoint::Named(..) => Self::Named,
        }
    }
}

impl From<HandshakeEnd> for Refusal {
    fn from(end: HandshakeEnd) -> Self {
        match end {
            HandshakeEnd::Closed(reason) => Refusal::HandshakeClosed(reason),
            HandshakeEnd::Ended(how) => Refusal::HandshakeEnded(how),
        }
    }
}

/// What the session does in the making of each of its links' sessions, in the engine's own types
/// (`TransportState::place_wire`): the transport makes the link's actions in its owner's row and
/// places its pump; the session tells its tables of the link and says what the link's pump hands its
/// reads to and what its face keeps of the link. `L` is the type the
/// stack's shared handle on a link reads it as (`crate::session_drive::SharedPump::Link`), and `D`
/// the type the link's actions send through it as (`crate::session_drive::SharedPump::Sink`): each
/// the stack's own type where its set of links is closed, the link's trait where it is open. The
/// pump reads the link through a reference that counts nothing (`CellRef`), with nothing of the
/// session's between them, so what a face reads of its link (`RowLink::facts`) is the link the
/// pump steps.
pub trait LinkCalls<
    C: ClockSource + 'static,
    K: LockKind = crate::sync::Shared,
    L: ?Sized + DynLink = dyn SessionDatagramLink,
    D: ?Sized + BoxedLinkDriver + 'static = dyn BoxedLinkDriver,
>
{
    /// What the owner of a link's session hands each step of it (`TransportState::place_wire`).
    type Dispatch;
    /// The session's half of a link, as its face keeps it.
    type Session;

    /// The link of face `face`, sending through `actions`, made: the session's tables are told of
    /// it before it carries anything. `key_form` is the key-wire form stated for the endpoint the
    /// link was dialled to or taken on, `None` in a build whose nodes share no key ids.
    fn link_made(
        &mut self,
        face: FaceId,
        actions: &SessionHandle<C, D, K>,
        key_form: Option<KeyWireForm>,
    );

    /// What the owner of the link of face `face` hands each step of its session, written at
    /// `records`, where the owner keeps it, so it is never a value of the making's frames; and what
    /// the face keeps of the link: its actions.
    fn wire_parts<'r>(
        &self,
        face: FaceId,
        actions: SessionHandle<C, D, K>,
        records: RecordsPlace<'r, Self::Dispatch>,
    ) -> (RecordsWritten<'r, Self::Dispatch>, Self::Session);
}

/// The place the owner of a link keeps the records each step of its session is handed, lent to the
/// making's calls ([`LinkCalls::wire_parts`]), which write them there.
pub struct RecordsPlace<'r, D>(&'r mut core::mem::MaybeUninit<D>);

impl<'r, D> RecordsPlace<'r, D> {
    /// The place `at`, which holds nothing.
    #[inline(always)]
    pub fn new(at: &'r mut core::mem::MaybeUninit<D>) -> Self {
        Self(at)
    }

    /// The records written whole at the place.
    #[inline(always)]
    pub fn write(self, records: D) -> RecordsWritten<'r, D> {
        RecordsWritten(self.0.write(records))
    }
}

/// Records written at their place ([`RecordsPlace::write`]), owned by this value until the making
/// is whole ([`Self::keep`]): a making refused after they were written drops them where they lie,
/// so no place is left holding half of a link.
pub struct RecordsWritten<'r, D>(&'r mut D);

impl<D> RecordsWritten<'_, D> {
    /// The making is whole: the records stay at their place, the owner's to drop.
    #[inline(always)]
    pub fn keep(self) {
        core::mem::forget(self);
    }
}

impl<D> Drop for RecordsWritten<'_, D> {
    fn drop(&mut self) {
        // SAFETY: the records were written whole at their place (`RecordsPlace::write`) and are
        // owned by this value alone, which nothing reads after this.
        unsafe { core::ptr::drop_in_place::<D>(&mut *self.0) }
    }
}

/// What the transport reads of a multicast group a session joined, each a face of its own: the
/// group's face, its input and its time due, its stop, and, where the session asks and answers
/// queries, what the group holds of those. A group that does neither answers as one that holds
/// nothing. Its members are the peers of its face in the session's face table.
pub trait GroupRecord {
    /// The face the group's tables are in.
    fn id(&self) -> FaceId;

    /// Whether the group's task took a datagram since this was last asked.
    fn took_input(&self) -> bool;

    /// Whether the group's task took a datagram since [`Self::took_input`] was last asked,
    /// without asking it: what the step that read it goes on by.
    fn holds_input(&self) -> bool;

    /// What a read waits on for the group socket's next datagram, while the group's session runs
    /// and its stack gives one.
    fn input(&self) -> Option<LinkWait>;

    /// Whether the group's session runs over a stack that gives no wait for its input, so that it
    /// is looked at on its tick.
    fn unwaited(&self) -> bool;

    /// Ask the group's session to stop: at its next step it tells the group it leaves and lets the
    /// group's link go.
    fn stop(&self);

    /// Where an answer to a query that came in on the group under `generation` goes, while its
    /// session runs: `None` for a query that came in elsewhere.
    fn answer_sink(&self, generation: u64) -> Option<&dyn ResponseSink> {
        let _ = generation;
        None
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::ToString;
    use wz_session_core::caps;
    use wz_session_core::close_reason::CloseReason;
    use wz_session_core::transport_refusal::{
        EndpointRefusal, HandshakeLoss, LinkOpenError, TransportRefusal,
    };

    use crate::faces::EndpointRole;

    /// Records that count their drops in `dropped`.
    struct Counted<'a> {
        dropped: &'a core::cell::Cell<u32>,
    }

    impl Drop for Counted<'_> {
        fn drop(&mut self) {
            self.dropped.set(self.dropped.get() + 1);
        }
    }

    /// Records written at their place are dropped there, once, when the making is refused after
    /// them, so no place is left holding half of a link; kept, they stay whole at the place, the
    /// owner's; a place never written holds nothing to drop. Turned red by `RecordsWritten`'s drop
    /// left out (the refused making's records leak at the place, which the next link overwrites),
    /// or run on a kept making (the owner's records dropped under it).
    #[test]
    fn records_written_at_their_place_go_with_a_refused_making() {
        let dropped = core::cell::Cell::new(0);
        let mut place = core::mem::MaybeUninit::uninit();
        {
            let _never_written = RecordsPlace::new(&mut place);
        }
        assert_eq!(
            dropped.get(),
            0,
            "CONTROL: a place never written drops nothing"
        );
        let written = RecordsPlace::new(&mut place).write(Counted { dropped: &dropped });
        assert_eq!(
            dropped.get(),
            0,
            "CONTROL: written whole, nothing dropped yet"
        );
        drop(written);
        assert_eq!(
            dropped.get(),
            1,
            "a refused making drops the records where they lie"
        );
        RecordsPlace::new(&mut place)
            .write(Counted { dropped: &dropped })
            .keep();
        assert_eq!(dropped.get(), 1, "a whole making leaves them at the place");
        // SAFETY: the kept records are whole at the place, and this is their one drop.
        unsafe { place.assume_init_drop() };
        assert_eq!(
            dropped.get(),
            2,
            "the owner's drop is the kept records' one"
        );
    }

    /// An endpoint a dial reached or a link was taken on is named by its row of the config's lists:
    /// a dial's row as one to dial, a port's as one to listen on, one named apart as such. Turned
    /// red by a row named in the other role's list.
    #[test]
    fn an_endpoint_is_named_by_its_row_of_the_configs_lists() {
        assert_eq!(
            EndpointAt::from(&DialEndpoint::Listed(1)),
            EndpointAt::Dial(1)
        );
        #[cfg(feature = "listen")]
        {
            assert_eq!(
                EndpointAt::from(&DialEndpoint::Port(2)),
                EndpointAt::Listen(2)
            );
            let named = wz_session_core::locator_directory::LocatorText::try_from("tcp/1.2.3.4:1")
                .expect("a row");
            assert_eq!(
                EndpointAt::from(&DialEndpoint::Named(named, None)),
                EndpointAt::Named
            );
        }
        assert_eq!(EndpointRole::Dial.at(3), EndpointAt::Dial(3));
        assert_eq!(EndpointRole::Listen.at(3), EndpointAt::Listen(3));
    }

    /// The walk over a session's endpoints keeps each endpoint it passes as the refusal of an
    /// endpoint to dial, by its row, and that refusal is smaller than one row of text: the walk
    /// moves no text. Turned red by the endpoint named in another role, or a text kept in it.
    #[test]
    fn a_walks_refusal_is_the_unreachable_endpoint_by_its_row() {
        let why = Refusal::Link(LinkOpenError::Refused);
        assert_eq!(
            TransportRefusal::unreachable(EndpointAt::from(&DialEndpoint::Listed(1)), why),
            TransportRefusal::Unreachable(EndpointRefusal::new(EndpointAt::Dial(1), why))
        );
        assert!(core::mem::size_of::<TransportRefusal>() < caps::MAX_LOCATOR_LEN);
    }

    /// A handshake's end reads as the refusal of its endpoint with the same reason: the peer's
    /// Close apart from this end's and from a link lost, and a handshake unanswered apart from a
    /// dial unanswered. Turned red by two ends read as one refusal.
    #[test]
    fn a_handshake_end_reads_as_its_refusal() {
        assert_eq!(
            Refusal::from(HandshakeEnd::Closed(CloseReason::Generic)),
            Refusal::HandshakeClosed(CloseReason::Generic)
        );
        for how in [
            HandshakeLoss::LinkLost,
            HandshakeLoss::ClosedByPeer,
            HandshakeLoss::Unanswered,
        ] {
            assert_eq!(
                Refusal::from(HandshakeEnd::Ended(how)),
                Refusal::HandshakeEnded(how)
            );
        }
        assert_eq!(
            EndpointRefusal::new(EndpointAt::Unnamed, Refusal::LinkLost).to_string(),
            "the link was lost"
        );
    }

    /// A group that answers no query and reports no link reads as one that holds nothing of them:
    /// no answer goes to it.
    #[test]
    fn a_group_that_states_none_of_its_readings_holds_nothing() {
        struct Bare;
        impl GroupRecord for Bare {
            fn id(&self) -> FaceId {
                7
            }
            fn took_input(&self) -> bool {
                false
            }
            fn holds_input(&self) -> bool {
                false
            }
            fn input(&self) -> Option<LinkWait> {
                None
            }
            fn unwaited(&self) -> bool {
                true
            }
            fn stop(&self) {}
        }
        let group = Bare;
        assert!(group.answer_sink(3).is_none());
        assert_eq!(group.id(), 7);
    }
}
