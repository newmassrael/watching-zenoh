// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The order in which a peer hands what crosses its region from the gateways it is linked to over to
//! a new one.
//!
//! What crosses into and out of a region of peers is carried for a peer by one of the gateways the
//! peer is linked to, and each gateway works out which by the links it knows of the peer
//! (`zenoh/src/net/routing/dispatcher/tables.rs` @ `impl InterRegionFilter<'_> {`). An older gateway
//! that was not told of a newer one reads itself the peer's only gateway, and one that was told
//! leaves the peer to the newer one where that is the primary. No message orders what two links
//! carry; one link keeps its own order. So the peer takes three steps, each behind the one before:
//!
//! 1. It declares to the new gateway what it declares to the others, and sends a question behind
//!    the declarations: an Interest for the tokens now alive on a key no node declares one on
//!    (`wz_session_core::wz_root::LINK_BARRIER_KEY`), which every node answers with its Final alone.
//! 2. The Final says that the new gateway holds the declarations ([`Handover::answer`]). Until then
//!    the lists the older gateways are told leave the peer's links out ([`Handover::waits_for`]), so
//!    they go on carrying: a gateway that never answers costs nothing, and no time bounds the step.
//! 3. The older gateways are told of the link. A message the peer itself sends goes to the new
//!    gateway from here on and not before ([`Handover::left_out`]): the older gateways carry each one
//!    they read before the list, and none they read after it.
//!
//! What the peer sends is so carried once. What it is sent is carried at least once: by the older
//! gateways and the new one both from the answer until each older one has read the list, and what
//! comes twice the peer knows by its timestamp where it has one.

/// How the send of a question to a gateway went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// It went, under this Interest id.
    Under(u64),
    /// Its link had no room for it: it is to be sent again.
    NoRoom,
    /// Its link takes no such question: nothing waits for this gateway.
    Never,
}

/// Where one face of a peer stands in the peer's handing over from its gateways to a new one. The
/// peer numbers its links to gateways from 1 as they come up; a face that is no gateway has the
/// number 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Handover {
    /// This gateway's own link.
    link: u32,
    /// The newest link this gateway was told of, its own at first.
    told: u32,
    /// The Interest id of the question sent behind the peer's declarations, 0 before it is sent.
    question: u64,
    /// Whether the gateway holds the peer's declarations.
    holds: bool,
}

impl Handover {
    /// The number of a link that comes up now, after every one `others` had or were told of.
    pub fn next_link(others: impl Iterator<Item = Self>) -> u32 {
        others
            .map(|other| other.link.max(other.told))
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    /// The gateway behind the link `link`, which has just come up: its first list names every link
    /// before it, and it holds nothing yet.
    pub fn of_new(link: u32) -> Self {
        Self {
            link,
            told: link,
            question: 0,
            holds: false,
        }
    }

    /// The number of this gateway's link, 0 for a face that is no gateway.
    pub fn link(&self) -> u32 {
        self.link
    }

    /// The newest link this gateway was told of.
    pub fn told(&self) -> u32 {
        self.told
    }

    /// Whether the question is to be sent once the peer's declarations were.
    pub fn owes_question(&self) -> bool {
        self.link != 0 && !self.holds && self.question == 0
    }

    /// The Interest `id` went to this gateway behind the peer's declarations.
    pub fn ask(&mut self, id: u64) {
        self.question = id;
    }

    /// The Interest id of the last question sent to this gateway, 0 before the first.
    pub fn question(&self) -> u64 {
        self.question
    }

    /// Nothing waits for this gateway: no older one is there to hand over, or no question can be
    /// sent to it.
    pub fn hold(&mut self) {
        self.holds = true;
    }

    /// The Final of the Interest `id` came from this gateway: whether it answers the last question.
    /// Where the peer `declared` more since it was sent, the answer does not speak of that, and the
    /// question is owed again.
    pub fn answer(&mut self, id: u64, declared: bool) -> bool {
        let answers = self.question != 0 && !self.holds && self.question == id;
        if answers {
            self.question = 0;
            self.holds = !declared;
        }
        answers
    }

    /// Whether the list of the peer's links this face is told waits for `other`: a newer gateway
    /// that does not hold the peer's declarations yet.
    pub fn waits_for(&self, other: &Self) -> bool {
        other.link > self.link && !other.holds
    }

    /// This gateway is told of every link up to `link`.
    pub fn tell(&mut self, link: u32) {
        self.told = link;
    }

    /// Whether what the peer sends to `other` as well does not go to this gateway: `other` is older
    /// and was not told of this one, so it carries what it reads as the peer's only gateway.
    pub fn left_out(&self, other: &Self) -> bool {
        other.link != 0 && other.link < self.link && other.told < self.link
    }
}

#[cfg(test)]
mod tests {
    use super::Handover;

    /// The first gateway, which holds what the peer declared, and one that has just come up.
    fn first_and_second() -> (Handover, Handover) {
        let mut first = Handover::of_new(Handover::next_link(core::iter::empty()));
        first.hold();
        let second = Handover::of_new(Handover::next_link([first].into_iter()));
        (first, second)
    }

    /// The older gateway is told of the new one only once that answered behind the declarations, and
    /// what the peer sends goes to the new one only once the older was told. A face that is no
    /// gateway is asked nothing, waits as the older one does and is never left out. Turned red by a
    /// Final of another interest taken for the answer, or by a gateway let in before the list.
    #[test]
    fn an_older_gateway_is_told_of_a_new_one_that_holds_the_declarations() {
        let (mut first, mut second) = first_and_second();
        let plain = Handover::default();
        assert!(second.owes_question() && !first.owes_question() && !plain.owes_question());
        assert!(first.waits_for(&second) && plain.waits_for(&second));
        assert!(!second.waits_for(&first) && !second.waits_for(&second));
        assert!(second.left_out(&first) && !first.left_out(&second));
        assert!(!second.left_out(&plain) && !plain.left_out(&first));

        second.ask(7);
        assert!(!second.owes_question());
        assert!(!second.answer(6, false) && !first.answer(7, false));
        assert!(first.waits_for(&second));
        assert!(second.answer(7, false));
        assert!(!second.answer(7, false), "answered once");
        assert!(!first.waits_for(&second));
        assert!(second.left_out(&first), "the older was not told yet");
        first.tell(second.link());
        assert!(!second.left_out(&first));
    }

    /// An answer that does not speak of what the peer declared since is no end of the wait, and the
    /// question is owed again. Turned red by a gateway held to hold what it may not have read.
    #[test]
    fn an_answer_that_misses_a_later_declaration_is_asked_for_again() {
        let (first, mut second) = first_and_second();
        second.ask(7);
        assert!(second.answer(7, true), "the answer is no one else's");
        assert!(second.owes_question() && first.waits_for(&second));
        second.ask(9);
        assert!(!second.answer(7, false), "not the last question's");
        assert!(second.answer(9, false) && !first.waits_for(&second));
    }

    /// Of two new gateways each is waited for on its own, and the peer sends to neither before each
    /// one older than it was told. A number is not given twice while a gateway remembers it. Turned
    /// red by a wait for one gateway that another's answer ends.
    #[test]
    fn each_new_gateway_is_waited_for_on_its_own() {
        let (mut first, mut second) = first_and_second();
        let mut third = Handover::of_new(Handover::next_link([first, second].into_iter()));
        third.hold();
        assert!(first.waits_for(&second) && !first.waits_for(&third));
        assert!(!second.waits_for(&third) && !third.waits_for(&second));
        second.tell(third.link());
        assert!(!third.left_out(&second) && third.left_out(&first));
        second.hold();
        assert!(!first.waits_for(&second));
        first.tell(third.link());
        assert!(!third.left_out(&first) && !second.left_out(&first));
        assert_eq!(Handover::next_link([first].into_iter()), 4);
    }
}
