// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A made member of a multicast group, over the made implementation that has its upper tester. A
//! batch of a group has no length before it.

use super::*;

const LINK: &str = "link";

pub(super) struct Member {
    /// Its upper tester, and what writes its messages.
    writer: Implementation,
    /// Whether it took the lower tester as a member.
    joined: bool,
    /// Until when it is out of its group, and has nothing of what is sent to it.
    away: Option<Instant>,
}

impl Member {
    pub(super) fn above(writer: Implementation) -> Self {
        Member {
            writer,
            joined: false,
            away: None,
        }
    }

    /// Sends its Join, as it does when its session opens.
    fn joins(&mut self, now: Instant) {
        const JOIN: u8 = 0x47;
        const IN_SECONDS: u8 = 0x20;
        const SIZED: u8 = 0x40;
        const EXTENDED: u8 = 0x80;
        let fault = self.writer.fault;
        let mut head = JOIN;
        let mut sizes = SIZES.to_vec();
        let mut lease: &[u8] = &[0x90, 0x4e];
        let mut next: &[u8] = &[5, 6];
        // The first number past 28 bits.
        const PAST: &[u8] = &[0x80, 0x80, 0x80, 0x80, 0x01];
        let mut priorities = Vec::new();
        match fault {
            Fault::SendsNothing => return,
            Fault::KeepsFirst => self.writer.says(LINK, now, vec![0x04]),
            Fault::OtherSizes => sizes[2] = 0x04,
            Fault::StatesNoSizes => {
                head &= !SIZED;
                sizes.clear();
            }
            Fault::LeaseInSeconds => {
                head |= IN_SECONDS;
                lease = &[10];
            }
            Fault::OtherLease => lease = &[3],
            Fault::PassesResolution => next = &[5, 0x80, 0x80, 0x80, 0x80, 0x01],
            Fault::StatesPriorities => priorities = vec![1; 16],
            Fault::PriorityPassesResolution => priorities = [&[1; 15], PAST].concat(),
            _ => {}
        }
        if !priorities.is_empty() {
            head |= EXTENDED;
            priorities.splice(0..0, [0x51, u8::try_from(priorities.len()).unwrap()]);
        }
        let join = [&[head, 9, 0x31], &ZID[..], &sizes, lease, next, &priorities];
        self.writer.says(LINK, now, join.concat());
    }

    /// Takes one datagram of the lower tester, a member of the zenoh id `member-1`.
    fn receives(&mut self, message: &[u8], now: Instant) {
        const JOIN_IN_SECONDS: u8 = 0x67;
        const FRAME: u8 = 0x25;
        /// How long it is out of a group it left: less than its peer waits to announce itself again.
        const AWAY_US: Instant = 500_000;
        if self.away.is_some_and(|until| now < until) {
            return;
        }
        match message[0] {
            JOIN_IN_SECONDS => {
                assert_eq!(message[1..3], [9, 0x71], "a peer's");
                assert_eq!(message[3..11], *b"member-1");
                let same = message[11..14] == SIZES;
                self.joined |= same || self.writer.fault == Fault::TakesAnyMember;
                if !same && self.writer.fault == Fault::LeavesGroup {
                    self.away = Some(now + AWAY_US);
                }
            }
            FRAME if self.joined => self.writer.takes(&message[2..], now),
            FRAME => {}
            other => panic!("{other} is not sent to a group"),
        }
    }
}

impl SystemAdapter for Member {
    fn send(&mut self, system_port: &str, crossing: &Crossing, now: Instant) {
        let Crossing::Octets { octets, .. } = crossing else {
            panic!("a message of a codec crosses as its octets");
        };
        if system_port == LINK {
            return self.receives(octets, now);
        }
        let opened = self.writer.listens;
        let opens = octets.windows(9).any(|at| at == b"listen_on");
        if opens && self.writer.fault == Fault::Silent {
            return;
        }
        self.writer.send(system_port, crossing, now);
        if self.writer.listens && !opened {
            self.joins(now);
        }
    }

    fn next_input(&self) -> Option<Instant> {
        self.writer.next_input()
    }

    fn take_inputs_due(&mut self, now: Instant) -> Vec<(String, Crossing)> {
        let mut due = self.writer.take_inputs_due(now);
        for (port, crossing) in &mut due {
            if let (LINK, Crossing::Octets { type_name, .. }) = (port.as_str(), crossing) {
                *type_name = "batch".to_string();
            }
        }
        due
    }
}
