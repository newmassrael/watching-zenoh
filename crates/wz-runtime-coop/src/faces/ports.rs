// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ports a session listens on ([`Ports`]): their rows, whether they are held, and the two
//! readings every hold of the session takes of them, whether a port is to be asked and when the
//! first is to be listened on again. Every hold reads them as it lets the session go, and a port
//! changes only at an open, an accept, a refusal or a wait, so the readings are written where a
//! change ends ([`PortsEdit`]) and read as two words, not walked off the rows at each hold.

use super::*;

/// The ports' rows, whether they are held, and the readings taken of them. Its fields are this
/// module's alone: the rows and the hold change only through [`Ports::edit`], whose end writes
/// the readings, so no change is left unread by the next hold.
pub(super) struct Ports<T, S: Storage> {
    rows: BoundedVec<PortRow<T>, ENDPOINT_TEXT_ROWS, S>,
    /// Whether the ports are held (`LinkSupervisor::hold_ports`).
    held: bool,
    /// The earliest time a row's port is to be listened on again, `u64::MAX` for none, and that
    /// row.
    again: (u64, usize),
    /// Whether a port is to be asked at the next step (`LinkSupervisor::ports_to_ask`).
    asked: bool,
}

impl<T, S: Storage> Ports<T, S> {
    /// The ports kept in `rows`, not held.
    pub(super) fn over(rows: BoundedVec<PortRow<T>, ENDPOINT_TEXT_ROWS, S>) -> Self {
        let mut ports = Self {
            rows,
            held: false,
            again: (u64::MAX, 0),
            asked: false,
        };
        ports.settle();
        ports
    }

    /// The ports' rows, in the order of the list the session listens on.
    pub(super) fn rows(&self) -> &[PortRow<T>] {
        &self.rows
    }

    /// Whether the ports are held.
    pub(super) fn held(&self) -> bool {
        self.held
    }

    /// When the first port to be listened on again is, and its row: `u64::MAX` for none.
    pub(super) fn again(&self) -> (u64, usize) {
        self.again
    }

    /// Whether a port is to be asked at the next step: one that listens and is asked at every
    /// step or that a wait found ready, unless the ports are held; one whose open is under way;
    /// and one whose refusal the session has not judged yet.
    pub(super) fn asked(&self) -> bool {
        self.asked
    }

    /// The ports to change: their readings are written again as the change ends.
    pub(super) fn edit(&mut self) -> PortsEdit<'_, T, S> {
        PortsEdit(self)
    }

    /// Write both readings off the rows in one walk, and each port's ask (`Listening::ask`).
    // Out of line: one walk for every change's end, each of which would repeat it inlined.
    #[inline(never)]
    fn settle(&mut self) {
        let mut again = (u64::MAX, 0);
        let mut asked = false;
        for (row, port) in self.rows.iter_mut().enumerate() {
            let listening = match port {
                PortRow::Free => continue,
                PortRow::Held(listening) => listening,
                #[cfg(feature = "listen-in-background")]
                PortRow::Apart { at_us, .. } => {
                    if *at_us < again.0 {
                        again = (*at_us, row);
                    }
                    continue;
                }
            };
            listening.ask = listening.ask_for(self.held);
            asked |= match listening.state {
                PortState::Listening => {
                    !self.held
                        && ((listening.on.is_none() && !listening.asleep()) || listening.ready)
                }
                PortState::UnderWay | PortState::Refused => true,
                PortState::Again(at_us) => {
                    if at_us < again.0 {
                        again = (at_us, row);
                    }
                    false
                }
            };
        }
        self.again = again;
        self.asked = asked;
    }
}

/// A change of the ports ([`Ports::edit`]): the rows and the hold, to change; its end writes
/// the readings the next hold of the session reads.
pub(super) struct PortsEdit<'a, T, S: Storage>(&'a mut Ports<T, S>);

impl<T, S: Storage> PortsEdit<'_, T, S> {
    /// The rows, to change.
    pub(super) fn rows(&mut self) -> &mut BoundedVec<PortRow<T>, ENDPOINT_TEXT_ROWS, S> {
        &mut self.0.rows
    }

    /// Whether the ports are held.
    pub(super) fn held(&self) -> bool {
        self.0.held
    }

    /// Hold the ports while `held`, or let them go.
    pub(super) fn hold(&mut self, held: bool) {
        self.0.held = held;
    }
}

impl<T, S: Storage> Drop for PortsEdit<'_, T, S> {
    fn drop(&mut self) {
        self.0.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A port in its row, listening or as `state` says, asked at every step (it names no wait).
    fn port(state: PortState) -> PortRow<()> {
        PortRow::Held(Listening {
            listener: Some(()),
            endpoint: None,
            on: None,
            ready: false,
            #[cfg(any(feature = "quic", feature = "serial"))]
            asleep: false,
            state,
            pace: None,
            ask: Ask::Not,
        })
    }

    /// The ports of `rows`.
    fn ports(rows: impl IntoIterator<Item = PortRow<()>>) -> Ports<(), Static> {
        let mut table = BoundedVec::default();
        for row in rows {
            assert!(table.push(row).is_ok(), "a row of the build's bound");
        }
        Ports::over(table)
    }

    /// Both readings follow every change of the rows and of the hold as the change ends: the
    /// ports made, held and let go, a port refused to be listened on again, one under way, one
    /// let go of. Turned red by an edit whose end writes no reading (`PortsEdit`'s drop), or by
    /// ports made with readings no walk wrote.
    #[test]
    fn the_readings_follow_every_change_as_it_ends() {
        let mut table = ports([PortRow::Free, port(PortState::Listening)]);
        assert!(
            table.asked(),
            "a port asked at every step, read as the ports are made"
        );
        assert_eq!(table.again(), (u64::MAX, 0), "none to listen on again");

        table.edit().hold(true);
        assert!(table.held());
        assert!(!table.asked(), "a held port that listens is not asked");
        table.edit().hold(false);
        assert!(table.asked(), "let go, it is asked again");

        table.edit().rows()[1] = port(PortState::Again(100));
        assert!(
            !table.asked(),
            "a port to be listened on again is not asked"
        );
        assert_eq!(table.again(), (100, 1), "its time and its row");

        table.edit().rows()[0] = port(PortState::Again(50));
        assert_eq!(table.again(), (50, 0), "the earliest of two");

        table.edit().rows()[0] = port(PortState::UnderWay);
        assert!(
            table.asked(),
            "a port whose open is under way is asked, held or not"
        );
        assert_eq!(table.again(), (100, 1));

        table.edit().rows().clear();
        assert!(!table.asked(), "no port, none to ask");
        assert_eq!(table.again(), (u64::MAX, 0));
    }

    /// Each port's ask follows every change of what it reads as the change ends: a port that
    /// names no wait is asked for a connection, one a wait names only once a wait found it ready,
    /// none while the ports are held; one whose open is under way is asked how the open went,
    /// held or not; one refused or to be listened on again, and one with no listener, is asked
    /// nothing. Turned red by an ask that `Ports::settle` leaves unwritten, or by a reading of the
    /// wait, the readiness, the hold or the open left out of `Listening::ask`.
    #[test]
    fn each_ports_ask_follows_every_change_of_what_it_reads() {
        fn ask(table: &Ports<(), Static>) -> Ask {
            match &table.rows()[0] {
                PortRow::Held(listening) => listening.ask,
                _ => panic!("a held port"),
            }
        }
        fn listening<'a>(table: &'a mut PortsEdit<'_, (), Static>) -> &'a mut Listening<()> {
            match &mut table.rows()[0] {
                PortRow::Held(listening) => listening,
                _ => panic!("a held port"),
            }
        }
        let mut table = ports([port(PortState::Listening)]);
        assert_eq!(ask(&table), Ask::Port, "a port asked at every step");
        listening(&mut table.edit()).on = Some(WaitOn::Socket(3));
        assert_eq!(
            ask(&table),
            Ask::Not,
            "a port a wait names, not found ready"
        );
        listening(&mut table.edit()).ready = true;
        assert_eq!(ask(&table), Ask::Port, "found ready");
        table.edit().hold(true);
        assert_eq!(ask(&table), Ask::Not, "held");
        table.edit().hold(false);
        assert_eq!(ask(&table), Ask::Port, "let go");
        listening(&mut table.edit()).state = PortState::UnderWay;
        assert_eq!(ask(&table), Ask::Open, "an open under way");
        table.edit().hold(true);
        assert_eq!(ask(&table), Ask::Open, "an open under way, held");
        table.edit().hold(false);
        listening(&mut table.edit()).state = PortState::Again(10);
        assert_eq!(ask(&table), Ask::Not, "to be listened on again");
        {
            let mut edit = table.edit();
            let port = listening(&mut edit);
            port.state = PortState::Listening;
            port.listener = None;
        }
        assert_eq!(ask(&table), Ask::Not, "no listener");
    }

    /// A port's ask lies in room its row held already: the row of a port is as large as one with
    /// no ask, for a listener of no size and of a word's. Turned red by an `Ask` that grows the
    /// row, which would grow the RAM every port of a session holds.
    #[test]
    fn a_ports_ask_takes_no_room_of_its_row() {
        #[cfg(any(feature = "quic", feature = "serial"))]
        type Without<T> = (
            Option<T>,
            Option<usize>,
            Option<WaitOn>,
            bool,
            bool,
            PortState,
            Option<RetryPace>,
        );
        #[cfg(not(any(feature = "quic", feature = "serial")))]
        type Without<T> = (
            Option<T>,
            Option<usize>,
            Option<WaitOn>,
            bool,
            PortState,
            Option<RetryPace>,
        );
        assert_eq!(
            core::mem::size_of::<Listening<()>>(),
            core::mem::size_of::<Without<()>>()
        );
        assert_eq!(
            core::mem::size_of::<Listening<usize>>(),
            core::mem::size_of::<Without<usize>>()
        );
    }

    /// A port held while its open is under way, or refused and not judged yet, is asked all the
    /// same, as `LinkSupervisor::accept_at` looks at its open held or not. Turned red by a
    /// reading that reads the hold for every state.
    #[test]
    fn a_held_port_whose_open_is_not_settled_is_asked() {
        let mut table = ports([port(PortState::Refused)]);
        table.edit().hold(true);
        assert!(table.asked());
        table.edit().rows()[0] = port(PortState::Listening);
        assert!(
            !table.asked(),
            "CONTROL: the same port listening, held, is not asked"
        );
    }
}
