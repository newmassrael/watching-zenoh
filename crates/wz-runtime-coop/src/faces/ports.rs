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
    /// row: only the `listen-in-background` policy listens on a port again.
    #[cfg(feature = "listen-in-background")]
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
            #[cfg(feature = "listen-in-background")]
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
    #[cfg(feature = "listen-in-background")]
    pub(super) fn again(&self) -> (u64, usize) {
        self.again
    }

    /// Whether a port is to be asked at the next step: one that listens and is asked at every
    /// step, unless the ports are held; one whose open is under way; and one whose refusal the
    /// session has not judged yet. A port a wait found ready is asked off its mark (`PortsFound`).
    pub(super) fn asked(&self) -> bool {
        self.asked
    }

    /// The ports to change: their readings are written again as the change ends.
    pub(super) fn edit(&mut self) -> PortsEdit<'_, T, S> {
        PortsEdit(self)
    }

    /// Write both readings off the rows in one walk.
    // Out of line: one walk for every change's end, each of which would repeat it inlined.
    #[inline(never)]
    fn settle(&mut self) {
        #[cfg(feature = "listen-in-background")]
        let mut again = (u64::MAX, 0);
        let mut asked = false;
        for (row, port) in self.rows.iter().enumerate() {
            // Only a port to be listened on again is read by its row.
            #[cfg(not(feature = "listen-in-background"))]
            let _ = row;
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
            asked |= match listening.state {
                PortState::Listening => {
                    !listening.held_by(self.held) && listening.on.is_none() && !listening.asleep()
                }
                PortState::UnderWay | PortState::Refused => true,
                #[cfg(feature = "listen-in-background")]
                PortState::Again(at_us) => {
                    if at_us < again.0 {
                        again = (at_us, row);
                    }
                    false
                }
            };
        }
        #[cfg(feature = "listen-in-background")]
        {
            self.again = again;
        }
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
            #[cfg(any(feature = "quic", feature = "serial"))]
            asleep: false,
            state,
            #[cfg(feature = "listen-in-background")]
            pace: None,
            #[cfg(feature = "link-capacity")]
            full: Doublings::new(),
            #[cfg(feature = "listen-set")]
            held_apart: false,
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
        #[cfg(feature = "listen-in-background")]
        assert_eq!(table.again(), (u64::MAX, 0), "none to listen on again");

        table.edit().hold(true);
        assert!(table.held());
        assert!(!table.asked(), "a held port that listens is not asked");
        table.edit().hold(false);
        assert!(table.asked(), "let go, it is asked again");

        #[cfg(feature = "listen-in-background")]
        {
            table.edit().rows()[1] = port(PortState::Again(100));
            assert!(
                !table.asked(),
                "a port to be listened on again is not asked"
            );
            assert_eq!(table.again(), (100, 1), "its time and its row");

            table.edit().rows()[0] = port(PortState::Again(50));
            assert_eq!(table.again(), (50, 0), "the earliest of two");
        }
        #[cfg(not(feature = "listen-in-background"))]
        {
            table.edit().rows()[1] = PortRow::Free;
            assert!(!table.asked(), "a port let go of is not asked");
        }

        table.edit().rows()[0] = port(PortState::UnderWay);
        assert!(
            table.asked(),
            "a port whose open is under way is asked, held or not"
        );
        #[cfg(feature = "listen-in-background")]
        assert_eq!(table.again(), (100, 1));

        table.edit().rows().clear();
        assert!(!table.asked(), "no port, none to ask");
        #[cfg(feature = "listen-in-background")]
        assert_eq!(table.again(), (u64::MAX, 0));
    }

    /// A port's ask reads its state and the hold: one that listens is asked for a connection
    /// unless the ports are held, one a wait names alike (`LinkSupervisor::accept_at` asks it where
    /// the read's wait found it ready); one whose open is under way is asked how the open went,
    /// held or not; one refused or to be listened on again, and one with no listener, is asked
    /// nothing. Turned red by a hold or an open left out of `Listening::ask_for`.
    #[test]
    fn a_ports_ask_reads_its_state_and_the_hold() {
        fn ask(row: PortRow<()>, held: bool) -> Ask {
            match row {
                PortRow::Held(listening) => listening.ask_for(held),
                _ => panic!("a held port"),
            }
        }
        assert_eq!(ask(port(PortState::Listening), false), Ask::Port);
        assert_eq!(ask(port(PortState::Listening), true), Ask::Not, "held");
        let mut named = port(PortState::Listening);
        if let PortRow::Held(listening) = &mut named {
            listening.on = Some(WaitOn::Socket(3));
        }
        assert_eq!(ask(named, false), Ask::Port, "a port a wait names");
        assert_eq!(ask(port(PortState::UnderWay), false), Ask::Open);
        assert_eq!(
            ask(port(PortState::UnderWay), true),
            Ask::Open,
            "under way, held"
        );
        assert_eq!(ask(port(PortState::Refused), false), Ask::Not, "refused");
        #[cfg(feature = "listen-in-background")]
        assert_eq!(
            ask(port(PortState::Again(10)), false),
            Ask::Not,
            "listened on again"
        );
        let mut bare = port(PortState::Listening);
        if let PortRow::Held(listening) = &mut bare {
            listening.listener = None;
        }
        assert_eq!(ask(bare, false), Ask::Not, "no listener");
    }

    /// A port held apart is asked nothing and counted to ask by neither reading, while the other
    /// port is; one whose open is under way is asked held apart or not. Turned red by a reading or
    /// an ask that does not read the hold apart (`Listening::held_by`).
    #[cfg(feature = "listen-set")]
    #[test]
    fn a_port_held_apart_is_asked_nothing_and_the_other_is() {
        fn apart(state: PortState) -> PortRow<()> {
            let mut row = port(state);
            if let PortRow::Held(listening) = &mut row {
                listening.held_apart = true;
            }
            row
        }
        let mut table = ports([apart(PortState::Listening), port(PortState::Listening)]);
        assert!(table.asked(), "the other port is asked");
        table.edit().rows()[1] = apart(PortState::Listening);
        assert!(!table.asked(), "both held apart, none is");
        table.edit().rows()[1] = apart(PortState::UnderWay);
        assert!(table.asked(), "one under way is asked held apart");
        match apart(PortState::Listening) {
            PortRow::Held(listening) => assert_eq!(listening.ask_for(false), Ask::Not),
            _ => panic!("a held port"),
        }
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
