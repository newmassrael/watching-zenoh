// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One peer's row: what a session keeps of one face and its link, in one value of the session's
//! table of faces ([`crate::face_table::FaceTable`]), as zenoh-pico keeps a peer in one record
//! (`include/zenoh-pico/transport/transport.h` @ `typedef struct _z_transport_peer_unicast_t`):
//! the face's number and the life of its link, the columns of what its peer wrote, what its
//! watchers are still to be told, what its life left of the link, the link it holds, the dial
//! under way and what the engine keeps of the link beside them.
//!
//! The parts whose types are an engine's are named by the engine ([`PeerParts`]); the row lays
//! them out in one place and is the one owner of each. A row is many kilobytes and is written
//! where it lies, never moved: its columns are written through a pointer to each as its place is
//! taken, and the row is whole once they are.

use core::mem::MaybeUninit;
use core::ptr::addr_of_mut;

use crate::face_table::FaceUp;
use crate::link_life::{FaceLife, LinkRole, LinkTimes, UnicastLink};

/// The types an engine lays one peer's row out of ([`PeerRow`]).
pub trait PeerParts: 'static {
    /// The columns of what the face's peer wrote and is owed, and how the face reads its peer's
    /// Responses: the session's half of the face.
    type Row: 'static;
    /// What the face's watchers are still to be told of it.
    type Told: 'static;
    /// What the row keeps of its link while the link is in its handshake or up.
    type Placed: 'static;
    /// What the row keeps of a link made for the face whose handshake is not begun.
    type Made: 'static;
    /// A dial under way of the face's link.
    type Dial: 'static;
    /// Where the telling of the session's declarations to the link's peer stands.
    type Replay: 'static;
    /// What the link said of its peer when it came up, while it is up.
    type Facts: 'static;
    /// The rate limits of the session's ingress rules as the face's link runs them.
    type Ingress: 'static;
    /// What the face's links lost in the lives that ended.
    type Lost: 'static;
}

/// What a face holds for its link: nothing, a dial under way, or the link a dial made or a port
/// gave. Where the link stands (dialled, in its handshake, up, waiting, standing by) is the row's
/// life's alone ([`PeerRow::life`]); this is the I/O that life asks for. A dial under way lies in
/// the row's `dial`.
pub enum LinkStage<W, M = core::convert::Infallible> {
    /// No link: not dialled yet, between two dials, waiting to dial again, or standing by.
    Idle,
    /// A dial under way, in the row's `dial`.
    Dialing,
    /// A link made for the face whose handshake is not begun: the face's one owner of the link
    /// from its dial's answer to its placing, let go of with any link put in its place. No send
    /// goes through it.
    Made(M),
    /// A link in its handshake or established: the session's sends go through it once it is up.
    Placed(W),
}

impl<W, M> LinkStage<W, M> {
    /// What the row keeps of the link while it is in its handshake or up.
    pub fn placed(&self) -> Option<&W> {
        match self {
            LinkStage::Placed(placed) => Some(placed),
            _ => None,
        }
    }
}

/// One peer's row; see the module.
pub struct PeerRow<K: PeerParts> {
    /// The face's number, for as long as the session holds the face.
    pub id: u64,
    /// Where the face's link stands: the one state of it the session keeps, moved with the
    /// census of the session's faces (`FaceLife::input`).
    pub life: FaceLife,
    /// The session's half of the face: what its peer wrote and is owed.
    pub row: K::Row,
    /// What the face's watchers are still to be told of it.
    pub told: K::Told,
    /// What the face's life left of its link, written by the look at the life.
    pub up: FaceUp,
    /// Whether the row holds a face: a place taken for a face still being made, one whose face
    /// was dropped while the session keeps its row, and a group's hold none.
    pub held: bool,
    /// The dial under way of the face, while it dials: let go of before the link it made.
    pub dial: Option<K::Dial>,
    /// The link the face holds.
    pub link: LinkStage<K::Placed, K::Made>,
    /// Where the telling of the session's declarations to the link's peer stands.
    pub replay: K::Replay,
    /// What the link said of its peer when it came up, while it is up.
    pub facts: K::Facts,
    /// The rate limits of the session's ingress rules as the face's link runs them.
    pub ingress: K::Ingress,
    /// What the face's links lost in the lives that ended.
    pub lost: K::Lost,
}

impl<K: PeerParts> PeerRow<K> {
    /// The session's half of the row at `at`: what a maker of the set writes before the face's
    /// number and life are, and a region's walk reaches before the face is made.
    pub fn row_at(at: *mut Self) -> *mut K::Row {
        // An offset from the row's address, not a place reached through it: a pointer to no row
        // yet stays a pointer, and nothing is read.
        at.cast::<u8>()
            .wrapping_add(core::mem::offset_of!(Self, row))
            .cast()
    }

    /// Write the number and the life of the face the row at `at` is made for: `id`, and a life
    /// of `role` over `endpoints` endpoints counted in `times`, `Idle`, built where it lies.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and nothing else reaches the
    /// row's number and life; what they held is overwritten without being dropped.
    // Out of line: each face's open inlined the life's build in its row.
    #[inline(never)]
    pub unsafe fn write_face(
        at: *mut Self,
        id: u64,
        times: LinkTimes,
        role: LinkRole,
        endpoints: usize,
    ) {
        // SAFETY: the caller's contract; the life is written whole by `init_in` (a
        // `MaybeUninit<T>` has the layout of `T`, and a `FaceLife` the layout of its life).
        unsafe {
            addr_of_mut!((*at).id).write(id);
            UnicastLink::init_in(
                &mut *addr_of_mut!((*at).life).cast::<MaybeUninit<UnicastLink>>(),
                times,
                role,
                endpoints,
            );
        }
    }

    /// Write every part of the row at `at` beside its session's half, its number and its life:
    /// nothing told of the face yet, no link and no dial, and what the engine keeps of the link
    /// as it keeps it of none; held as a face by `held`.
    ///
    /// # Safety
    /// `at` is valid for writes of a `Self` and aligned for it, and nothing else reaches the
    /// parts written; what they held is overwritten without being dropped.
    // Out of line: one body for every place a session makes, whichever role it is made for.
    #[inline(never)]
    pub unsafe fn write_parts(at: *mut Self, held: bool)
    where
        K::Told: Default,
        K::Replay: Default,
        K::Facts: Default,
        K::Ingress: Default,
        K::Lost: Default,
    {
        // A part added to the row and not written here or by its makers above would be read
        // uninitialised: this names every field with no `..`, so adding one does not compile
        // until it is named, and so written, here.
        let _every_part_is_written = |row: &Self| {
            let Self {
                id: _,
                life: _,
                row: _,
                told: _,
                up: _,
                held: _,
                dial: _,
                link: _,
                replay: _,
                facts: _,
                ingress: _,
                lost: _,
            } = row;
        };
        // SAFETY: the caller's contract; each part is written once through a pointer to it.
        unsafe {
            addr_of_mut!((*at).told).write(K::Told::default());
            addr_of_mut!((*at).up).write(FaceUp::default());
            addr_of_mut!((*at).held).write(held);
            addr_of_mut!((*at).dial).write(None);
            addr_of_mut!((*at).link).write(LinkStage::Idle);
            addr_of_mut!((*at).replay).write(K::Replay::default());
            addr_of_mut!((*at).facts).write(K::Facts::default());
            addr_of_mut!((*at).ingress).write(K::Ingress::default());
            addr_of_mut!((*at).lost).write(K::Lost::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link_life::{LinkPhase, OpenRetry, PaceRule, Reconnect};

    /// A row whose parts are none of an engine's.
    struct Bare;

    impl PeerParts for Bare {
        type Row = ();
        type Told = ();
        type Placed = u8;
        type Made = u16;
        type Dial = ();
        type Replay = ();
        type Facts = ();
        type Ingress = ();
        type Lost = ();
    }

    /// The times a test's row counts its life in: none of them is reached, as nothing steps the
    /// life.
    const TIMES: LinkTimes = LinkTimes {
        open_timeout_ms: 1_000,
        redial_ms: None,
        dial_look_ms: 10,
        accept_timeout_ms: 1_000,
        open_retry: OpenRetry::Once,
        pace: PaceRule::PICO,
        reconnect: Reconnect::AT_ONCE,
        holds_retried_endpoint: false,
    };

    /// A row's face is written where the row lies: its number, and an `Idle` life of the role it
    /// was made for. Turned red by a `write_face` that leaves the number or the life unwritten.
    #[test]
    fn a_rows_face_is_its_number_and_an_idle_life_of_its_role() {
        let mut row = MaybeUninit::<PeerRow<Bare>>::uninit();
        let at = row.as_mut_ptr();
        // SAFETY: the row is this test's alone and aligned; only its number and life are written
        // and read, each through a pointer to it, and nothing of the row is dropped.
        let (id, phase, role) = unsafe {
            PeerRow::write_face(at, 7, TIMES, LinkRole::Taken, 0);
            let life = &*addr_of_mut!((*at).life);
            (*addr_of_mut!((*at).id), life.phase(), life.role())
        };
        assert_eq!(id, 7);
        assert_eq!(phase, LinkPhase::Idle);
        assert_eq!(role, LinkRole::Taken);
    }

    /// A row's parts beside its face are written as a place is taken: held as the maker says, no
    /// link, no dial, and the engine's parts as they are of no link. Turned red by a
    /// `write_parts` that wrote `held` as anything but what it was handed, or left a link or a
    /// dial in the row.
    #[test]
    fn a_rows_parts_are_written_holding_no_link_and_no_dial() {
        for held in [false, true] {
            let mut row = MaybeUninit::<PeerRow<Bare>>::uninit();
            let at = row.as_mut_ptr();
            // SAFETY: the row is this test's alone and aligned; only its parts are written and
            // read, each through a pointer to it, and nothing of the row is dropped.
            let (written, idle, dial) = unsafe {
                PeerRow::write_parts(at, held);
                (
                    *addr_of_mut!((*at).held),
                    matches!(*addr_of_mut!((*at).link), LinkStage::Idle),
                    (*addr_of_mut!((*at).dial)).is_none(),
                )
            };
            assert_eq!(written, held);
            assert!(idle, "no link");
            assert!(dial, "no dial");
        }
    }

    /// The stage keeps what the row holds of a link only once it is placed. Turned red by a
    /// stage read as placed while idle, dialing or made.
    #[test]
    fn a_stage_is_read_placed_only_once_placed() {
        assert_eq!(LinkStage::<u8, u16>::Idle.placed(), None);
        assert_eq!(LinkStage::<u8, u16>::Dialing.placed(), None);
        assert_eq!(LinkStage::<u8, u16>::Made(3).placed(), None);
        assert_eq!(LinkStage::<u8, u16>::Placed(5).placed(), Some(&5));
    }
}
