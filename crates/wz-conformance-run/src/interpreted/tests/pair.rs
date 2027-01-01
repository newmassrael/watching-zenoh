// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A made peer two clients dial, at once or one after the other, over the made implementation that
//! has its upper tester. Each session reads what comes on its link into channels of its own.

use super::*;

const LINKS: [&str; 2] = ["lt1", "lt2"];
const CONTROLS: [&str; 2] = ["ac_lt1", "ac_lt2"];

/// What a session holds of its channels and of what its peer declared, as [`Implementation`] does of
/// those of its own.
#[derive(Default)]
struct Channels {
    taken: [[u64; PRIORITIES]; 2],
    fragments: [[Vec<u8>; PRIORITIES]; 2],
    declared: Vec<(u8, String)>,
}

pub(super) struct Pair {
    /// Its upper tester, and what writes its messages.
    node: Implementation,
    /// The places it has for sessions, which it uses again.
    places: [Channels; 2],
    /// The place of the session on each link.
    held: [Option<usize>; 2],
    /// The zenoh id the InitSyn on each link stated.
    stated: [Vec<u8>; 2],
}

impl Pair {
    pub(super) fn above(mut node: Implementation) -> Self {
        // The clients ask for the numbers of 32 bits.
        node.largest = (1 << 28) - 1;
        node.links.clear();
        Pair {
            node,
            places: Default::default(),
            held: [None; 2],
            stated: Default::default(),
        }
    }

    /// Gives the session on the link `from` the first place no other has.
    fn begins(&mut self, from: usize) {
        let free = |place: &usize| !self.held.contains(&Some(*place));
        let place = match self.node.fault {
            Fault::SharesSessions => 0,
            _ => (0..LINKS.len()).find(free).expect("a place"),
        };
        self.held[from] = Some(place);
        self.node.links.push(LINKS[from]);
        let channels = &mut self.places[place];
        // The number before the initial one, which is 1.
        channels.taken = Default::default();
        if self.node.fault != Fault::RemembersPeer {
            channels.declared.clear();
        }
        if self.node.fault != Fault::KeepsFragments {
            channels.fragments = Default::default();
        }
    }

    /// Ends what it holds of the session on the link `from`.
    fn ends(&mut self, from: usize) {
        self.held[from] = None;
        self.node.links.retain(|link| *link != LINKS[from]);
        match self.node.fault {
            Fault::EndsEverySession => {
                self.node.queries.clear();
                for channels in &mut self.places {
                    channels.declared.clear();
                }
            }
            // It holds no link of a query.
            Fault::KnowsByRequest => {}
            _ => self.node.queries.retain(|of| of.link != LINKS[from]),
        }
    }

    /// Whether the OpenSyn on the link `from` is of a second link of a peer it has a session with,
    /// and is refused.
    fn refuses(&mut self, from: usize, now: Instant) -> bool {
        const LINK_MAXIMUM: u8 = 0x04;
        const INVALID: u8 = 0x02;
        let other = 1 - from;
        let second = self.held[other].is_some() && self.stated[other] == self.stated[from];
        if !second || self.node.fault == Fault::TakesSecondLink {
            return false;
        }
        let reason = match self.node.fault {
            Fault::RefusesSecondUnsaid => {
                // What keeps its session goes on the link it has.
                self.node.link = LINKS[other];
                return true;
            }
            Fault::RefusesSecondAsInvalid => INVALID,
            _ => LINK_MAXIMUM,
        };
        self.node.puts(now, &[0x03, reason]);
        if self.node.fault == Fault::EndsHeldSession {
            self.ends(other);
        }
        true
    }

    fn receives(&mut self, from: usize, message: &[u8], now: Instant) {
        const INIT_SYN: u8 = 0x01;
        const OPEN_SYN: u8 = 0x02;
        const CLOSE: u8 = 0x03;
        const FRAGMENT: u8 = 0x06;
        self.node.link = LINKS[from];
        match message[0] & 0x1f {
            CLOSE => {
                self.ends(from);
                if self.node.fault != Fault::LeavesLink {
                    self.node.says(CONTROLS[from], now, Vec::new());
                }
            }
            FRAGMENT => self.takes_fragment(from, message, now),
            of => {
                if of == OPEN_SYN {
                    if self.refuses(from, now) {
                        return;
                    }
                    self.begins(from);
                }
                let Some(place) = self.held[from] else {
                    // An InitSyn comes before its session has a place, and nothing else is read of
                    // a link that has none.
                    if of == INIT_SYN {
                        self.stated[from] = message[3..11].to_vec();
                        self.node.accepts(message, now);
                    }
                    return;
                };
                let declared = &mut self.places[place].declared;
                std::mem::swap(&mut self.node.declared, declared);
                self.node.accepts(message, now);
                std::mem::swap(&mut self.node.declared, declared);
            }
        }
    }

    /// Takes the reliable Fragment `message`, of no extension, of the session on the link `from`.
    fn takes_fragment(&mut self, from: usize, message: &[u8], now: Instant) {
        const RELIABLE: usize = 1;
        let channels = &mut self.places[self.held[from].expect("a session")];
        let (number, carried) = read_number(&message[1..]);
        let last = channels.taken[RELIABLE][DATA];
        if !self.node.comes_after(number, last) {
            return;
        }
        channels.taken[RELIABLE][DATA] = number;
        let follows = number == last + 1;
        std::mem::swap(&mut self.node.fragments, &mut channels.fragments);
        let on = (RELIABLE, DATA);
        self.node
            .takes_fragment(message[0], carried, on, follows, now);
        std::mem::swap(&mut self.node.fragments, &mut channels.fragments);
    }
}

impl SystemAdapter for Pair {
    fn start(&mut self) -> Result<RunsOn, TestSystemFailure> {
        self.node.start()
    }

    fn send(
        &mut self,
        system_port: &str,
        crossing: &Crossing,
        now: Instant,
    ) -> Result<(), TestSystemFailure> {
        let Some(from) = LINKS.iter().position(|link| *link == system_port) else {
            return self.node.send(system_port, crossing, now);
        };
        let Crossing::Octets { octets, .. } = crossing else {
            panic!("a message of a codec crosses as its octets");
        };
        self.receives(from, &octets[2..], now);
        Ok(())
    }

    fn next_input(&mut self, until: Option<Instant>) -> Result<Option<Instant>, TestSystemFailure> {
        self.node.next_input(until)
    }

    fn take_inputs_due(
        &mut self,
        now: Instant,
    ) -> Result<Vec<(String, Crossing)>, TestSystemFailure> {
        self.node.take_inputs_due(now)
    }

    fn close(self: Box<Self>) -> Result<(), TestSystemFailure> {
        Ok(())
    }
}
