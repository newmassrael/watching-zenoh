// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the machine of a group's node has its session do ([`Duty`]), as the group's table hands it to
//! whoever holds the lines of what the node declared ([`NodeDuties`]).

macro_rules! duties {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        /// One thing the machine of a node has its session do, by the name its document
        /// (`sources/session/proposed/group_member.scxml`) gives it.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Duty {
            $($(#[$doc])* $name),*
        }

        impl Duty {
            /// Each of them, in the order they are declared in.
            pub const ALL: &'static [Self] = &[$(Self::$name),*];
        }
    };
}

duties! {
    /// The node is a member again.
    Came,
    /// It is a member no more: each token of its the program holds is told gone, its lines kept.
    Went,
    /// No line of the node's is confirmed any more.
    LinesUnsure,
    /// The lines, and the numbers held, may be of a life that is over.
    DoubtLife,
    /// The same, behind a JOIN no frame went on from.
    DoubtLifeAgain,
    /// The lines in doubt end with the lease the held life had.
    LeaseLines,
    /// The lines the last doubt gave a lease are the life's that goes on.
    KeepFormer,
    /// The lines of the life before are over.
    EndLife,
    /// The lines said since the last JOIN are the held life's.
    SettleLines,
    /// The ask goes out.
    SayAsk,
    /// Each line told gone by the lease alone is told there again.
    TellHeld,
    /// The time the node has to answer an ask is counted from now: a subscriber made one.
    AwaitEnd,
    /// The line of the token said stands.
    StandLine,
    /// The same, but that it may have stood before the session: only a subscriber that asks for the tokens
    /// that stand is told.
    StandOld,
    /// The same, but that the life before may have said it: the line is sure no more than it was, and ends
    /// as the lines of that life do.
    StandFormer,
    /// The line of the token taken back is over.
    EndLine,
    /// Each line of a token the ask covered and no word confirmed is over.
    SweepAsked,
    /// The same of the lines of its subscribers and its queryables.
    SweepRest,
    /// Each line of the life before that no word confirmed since is over.
    SweepFormer,
    /// Each line of a token is counted as one let go of for want of a place.
    CountLines,
    /// The lines are let go of.
    DropLines,
}

/// How many bits of [`Duties`] say one duty.
const DUTY_BITS: u32 = 5;

/// How many duties the word of an event holds.
const DUTIES_HELD: u32 = u64::BITS / DUTY_BITS;

// None of them is said by the value that says there is none.
const _: () = assert!(Duty::ALL.len() < 1 << DUTY_BITS);

/// The duties of one event, in the order they are to be done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use = "the machine went on as if each was done"]
pub struct Duties(u64);

impl Duties {
    /// Those of an event that has none.
    pub const NONE: Self = Self(0);

    /// `duty` is to be done behind those recorded.
    pub(crate) fn record(&mut self, duty: Duty) {
        let at = u64::BITS.saturating_sub(self.0.leading_zeros());
        let at = at.next_multiple_of(DUTY_BITS);
        debug_assert!(
            at < DUTIES_HELD * DUTY_BITS,
            "an event has a node's session do no more"
        );
        self.0 |= (duty as u64).wrapping_add(1).checked_shl(at).unwrap_or(0);
    }

    /// Whether `duty` is one of them.
    pub fn has(mut self, duty: Duty) -> bool {
        self.any(|held| held == duty)
    }

    /// Whether there is none.
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }

    /// Those of a later event too, each once: what is put off to the end of a frame.
    fn also(&mut self, later: Self) {
        for duty in later {
            if !self.has(duty) {
                self.record(duty);
            }
        }
    }
}

impl Iterator for Duties {
    type Item = Duty;

    fn next(&mut self) -> Option<Duty> {
        let said = self.0 & ((1 << DUTY_BITS) - 1);
        self.0 >>= DUTY_BITS;
        let at = usize::try_from(said).ok()?.checked_sub(1)?;
        Duty::ALL.get(at).copied()
    }
}

/// The duties an event of one node of a group has its session do for the lines of what it declared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use = "the machine went on as if each was done"]
pub struct NodeDuties {
    /// The tag the node's records reach the observer under
    /// (`crate::driver_loop::InPlaceRecord::sender`), one for the node at whichever address.
    pub sender: u64,
    /// What to do, in its order.
    pub duties: Duties,
}

impl NodeDuties {
    /// Those of no event.
    pub const NONE: Self = Self {
        sender: 0,
        duties: Duties::NONE,
    };

    /// Those of a later event of the same node too, each once: what a holder that does them behind the
    /// frame the events are of keeps.
    pub fn also(&mut self, later: Self) {
        self.sender = later.sender;
        self.duties.also(later.duties);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(duties: &[Duty]) -> std::vec::Vec<Duty> {
        let mut recorded = Duties::NONE;
        for duty in duties {
            recorded.record(*duty);
        }
        assert!(duties.iter().all(|duty| recorded.has(*duty)));
        assert_eq!(recorded.is_none(), duties.is_empty());
        recorded.collect()
    }

    #[test]
    fn what_a_turn_recorded_is_told_in_its_order() {
        assert_eq!(told(&[]), []);
        for duty in Duty::ALL {
            assert_eq!(told(&[*duty]), [*duty]);
        }
        let both = [Duty::Went, Duty::Came, Duty::Came, Duty::DropLines];
        assert_eq!(told(&both), both);
        // As many as the word holds, the last value of a duty at its lower end.
        let full: std::vec::Vec<Duty> = (Duty::ALL.iter().rev().copied().cycle())
            .take(DUTIES_HELD as usize)
            .collect();
        assert_eq!(told(&full), full);
    }

    #[test]
    fn what_two_events_have_done_is_kept_once() {
        let of = |duties: &[Duty]| {
            let mut recorded = Duties::NONE;
            duties.iter().for_each(|duty| recorded.record(*duty));
            NodeDuties {
                sender: 3,
                duties: recorded,
            }
        };
        let mut kept = NodeDuties::NONE;
        for later in [
            &[Duty::SweepRest][..],
            &[],
            &[Duty::SweepRest, Duty::SweepAsked],
        ] {
            kept.also(of(later));
        }
        assert_eq!(kept, of(&[Duty::SweepRest, Duty::SweepAsked]));
    }
}
