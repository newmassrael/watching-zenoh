// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A made member of a multicast group, over the made implementation that has its upper tester. A
//! batch of a group has no length before it.

use super::*;

const LINK: &str = "link";
/// The header of the patch extension of a Join: id 7 and a 64-bit integer.
const PATCH: u8 = 0x27;

pub(super) struct Member {
    /// Its upper tester, and what writes its messages.
    writer: Implementation,
    /// Whether it took the lower tester as a member.
    joined: bool,
    /// The resolutions byte and the batch size it has, as a Join states them.
    sizes: [u8; 3],
    /// Until when it is out of its group, and has nothing of what is sent to it.
    away: Option<Instant>,
}

impl Member {
    /// A member of 32 bits, 32 bits and the batch size `batch`.
    pub(super) fn above(mut writer: Implementation, batch: u16) -> Self {
        let [low, high] = batch.to_le_bytes();
        writer.in_datagrams = true;
        writer.largest = (1 << 28) - 1;
        // It takes no member of another batch size than its own.
        writer.peer_takes = usize::from(batch);
        Member {
            writer,
            joined: false,
            sizes: [SIZES[0], low, high],
            away: None,
        }
    }

    /// Sends its Join, as it does when its session opens.
    fn joins(&mut self, now: Instant) {
        const JOIN: u8 = 0x47;
        const IN_SECONDS: u8 = 0x20;
        const SIZED: u8 = 0x40;
        /// The role and the length of its zenoh id.
        const PEER: u8 = 0x31;
        const ROUTER: u8 = 0x30;
        let fault = self.writer.fault;
        let mut head = JOIN;
        let mut sizes = self.sizes.to_vec();
        let mut lease: &[u8] = &[0x90, 0x4e];
        let mut next: &[u8] = &[5, 6];
        // The first number past 28 bits.
        const PAST: &[u8] = &[0x80, 0x80, 0x80, 0x80, 0x01];
        let mut priorities = Vec::new();
        let mut patch: &[u8] = &[PATCH, 1];
        let mut role = PEER;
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
            Fault::StatesNoPatch => patch = &[],
            Fault::StatesOtherRole => role = ROUTER,
            Fault::StatesPriorities => priorities = vec![1; 16],
            Fault::PriorityPassesResolution => priorities = [&[1; 15], PAST].concat(),
            _ => {}
        }
        if !priorities.is_empty() {
            let more = if patch.is_empty() { 0 } else { EXTENDED };
            let length = u8::try_from(priorities.len()).unwrap();
            priorities.splice(0..0, [0x51 | more, length]);
        }
        let extensions = [&priorities[..], patch].concat();
        if !extensions.is_empty() {
            head |= EXTENDED;
        }
        let join = [&[head, 9, role], &ZID[..], &sizes, lease, next, &extensions];
        self.writer.says(LINK, now, join.concat());
    }

    /// Takes one datagram of the lower tester, a member of the zenoh id `member-1`.
    fn receives(&mut self, datagram: &[u8], now: Instant) {
        const JOIN_IN_SECONDS: u8 = 0x27;
        const SIZED: u8 = 0x40;
        const VERSION: u8 = 9;
        const PATCHED: u8 = EXTENDED;
        const FRAME: u8 = 0x25;
        const FRAGMENT: u8 = 0x06;
        /// The sizes a Join without them states: 32 bits, 32 bits and 8192.
        const DEFAULTS: [u8; 3] = [0x0a, 0x00, 0x20];
        /// A Join's header, version, role and zenoh id, and its lease and two numbers.
        const JOIN_UNSIZED: usize = 11 + 3;
        /// How long it is out of a group it left: less than its peer waits to announce itself again.
        const AWAY_US: Instant = 500_000;
        if self.away.is_some_and(|until| now < until) {
            return;
        }
        let mut rest = datagram;
        while !rest.is_empty() {
            let length = match rest[0] {
                JOIN_IN_SECONDS => JOIN_UNSIZED,
                head if head == JOIN_IN_SECONDS | SIZED => JOIN_UNSIZED + SIZES.len(),
                head if head == JOIN_IN_SECONDS | SIZED | PATCHED => JOIN_UNSIZED + SIZES.len() + 2,
                FRAME => 2 + Implementation::length_of_push(&rest[2..]),
                // It runs to the end of the datagram.
                head if head & 0x1f == FRAGMENT => rest.len(),
                other => panic!("{other} is not sent to a group"),
            };
            let (message, after) = rest.split_at(length);
            rest = after;
            if message[0] == FRAME || message[0] & 0x1f == FRAGMENT {
                if self.joined {
                    self.writer.takes_numbered(message, now);
                }
                continue;
            }
            assert_eq!(message[2], 0x71, "a peer's");
            assert_eq!(message[3..11], *b"member-1");
            let sized = message[0] & SIZED != 0;
            let stated = match sized {
                true => &message[11..14],
                false => &DEFAULTS[..],
            };
            // The part of the resolutions byte in `bits` is its own, or it does not look.
            let is_own = |bits: u8, unread: Fault| {
                self.writer.fault == unread || stated[0] & bits == self.sizes[0] & bits
            };
            let same = match self.writer.fault {
                Fault::TakesAnyMember => true,
                Fault::TakesUnsizedAsOwn if !sized => true,
                Fault::RefusesUnsized if !sized => false,
                fault => {
                    (message[1] == VERSION || fault == Fault::TakesAnyVersion)
                        && is_own(0b0011, Fault::TakesAnyFrameResolution)
                        && is_own(0b1100, Fault::TakesAnyRequestResolution)
                        && stated[1..] == self.sizes[1..]
                }
            };
            if same && !self.joined {
                self.joined = true;
                let after_sizes = &message[if sized { 14 } else { 11 }..];
                self.takes_as_member(after_sizes);
            }
            if !same && self.writer.fault == Fault::LeavesGroup {
                self.away = Some(now + AWAY_US);
                return;
            }
        }
    }

    /// Takes the sender of a Join for a member. `stated` is what stands in the Join after its sizes:
    /// the lease, the next number of the reliable channel, that of the best-effort one, each of one
    /// byte, and the patch where it states one.
    fn takes_as_member(&mut self, stated: &[u8]) {
        let (mut reliable, mut best_effort) = (stated[1], stated[2]);
        if self.writer.fault == Fault::SwapsChannels {
            std::mem::swap(&mut reliable, &mut best_effort);
        }
        // The first number is the one after `taken`.
        let before = |next: u8| [u64::from(next).wrapping_sub(1) & self.writer.largest; PRIORITIES];
        self.writer.taken = [before(best_effort), before(reliable)];
        let patches = stated[3..] == [PATCH, 1];
        self.writer.patched = patches && self.writer.fault != Fault::StatesNoPatch;
    }
}

impl SystemAdapter for Member {
    fn start(&mut self) -> Result<RunsOn, TestSystemFailure> {
        self.writer.start()
    }

    fn send(
        &mut self,
        system_port: &str,
        crossing: &Crossing,
        now: Instant,
    ) -> Result<(), TestSystemFailure> {
        let Crossing::Octets { octets, .. } = crossing else {
            panic!("a message of a codec crosses as its octets");
        };
        if system_port == LINK {
            self.receives(octets, now);
            return Ok(());
        }
        let opened = self.writer.listens;
        let opens = octets.windows(9).any(|at| at == b"listen_on");
        if opens && self.writer.fault == Fault::Silent {
            return Ok(());
        }
        let sent = self.writer.send(system_port, crossing, now);
        if self.writer.listens && !opened {
            self.joins(now);
        }
        sent
    }

    fn next_input(&mut self, until: Option<Instant>) -> Result<Option<Instant>, TestSystemFailure> {
        self.writer.next_input(until)
    }

    fn take_inputs_due(
        &mut self,
        now: Instant,
    ) -> Result<Vec<(String, Crossing)>, TestSystemFailure> {
        let mut due = self.writer.take_inputs_due(now)?;
        for (port, crossing) in &mut due {
            if let (LINK, Crossing::Octets { type_name, .. }) = (port.as_str(), crossing) {
                *type_name = "batch".to_string();
            }
        }
        Ok(due)
    }

    fn close(self: Box<Self>) -> Result<(), TestSystemFailure> {
        Ok(())
    }
}
