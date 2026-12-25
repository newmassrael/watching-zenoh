// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! When a peer may declare over a new link to a gateway: once every gateway it was linked to before
//! has handled the list that names the new one.
//!
//! What crosses into a region of peers is carried to a peer by one of the gateways the peer is
//! linked to, and each gateway works out which by the links it knows of the peer
//! (`zenoh/src/net/routing/dispatcher/tables.rs` @ `impl InterRegionFilter<'_> {`). While an older
//! gateway has not handled the list that names a newer one, it reads itself the peer's only gateway
//! and carries what the newer one carries too, once the newer one holds the peer's declarations. No
//! message orders what two links carry. A link does keep its own order, though, so a question sent
//! behind the list is answered once the list was handled, and the peer holds its declarations
//! back from the new link until each older gateway has answered.
//!
//! The question is an Interest for the tokens now alive on a key no node declares one on
//! (`wz_session_core::wz_root::LINK_BARRIER_KEY`), which every node answers with its Final
//! alone. A gateway that does not answer is waited for as long as [`HANDLED_WITHIN_MS`].

/// How long the declarations of a new link wait for the older gateways to answer, in milliseconds.
pub const HANDLED_WITHIN_MS: u64 = 1_000;

/// How the send of a question to a gateway went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// It went, under this Interest id.
    Under(u64),
    /// Its link had no room for it: it is to be sent again.
    NoRoom,
    /// Its link takes no such question: nothing can wait for this gateway.
    Never,
}

/// What one gateway this node is linked to was told of the node's links to gateways and has
/// handled, and which of them its own declarations wait for. The node numbers its links to gateways
/// from 1 as they come up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandledLists {
    /// The last link this gateway was told of, or its own.
    told: u32,
    /// The last link told of before the last question was sent.
    asked: u32,
    /// The Interest id of that question.
    question: u64,
    /// The last link told of before the last question that was answered.
    handled: u32,
    /// This gateway's own link while its declarations wait, and 0 after.
    waits: u32,
}

impl HandledLists {
    /// The number of a link that comes up now, after every one `others` were told of.
    pub fn next_link(others: impl Iterator<Item = Self>) -> u32 {
        others
            .map(|other| other.told)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    /// The gateway behind the link `link`, which has just come up: the list it is told first names
    /// every link before it, and its declarations wait for the older gateways.
    pub fn of_new(link: u32) -> Self {
        Self {
            told: link,
            asked: link,
            question: 0,
            handled: link,
            waits: link,
        }
    }

    /// This gateway is told of the newer link `link`.
    pub fn tell(&mut self, link: u32) {
        self.told = link;
    }

    /// Whether this gateway was told of a link no question followed yet.
    pub fn owes_question(&self) -> bool {
        self.asked != self.told
    }

    /// The Interest `id` went to this gateway behind the last list it was told.
    pub fn ask(&mut self, id: u64) {
        self.asked = self.told;
        self.question = id;
    }

    /// The Interest id of the last question sent to this gateway, 0 before the first.
    pub fn question(&self) -> u64 {
        self.question
    }

    /// No question can be sent to this gateway: nothing waits for it.
    pub fn give_up(&mut self) {
        self.asked = self.told;
        self.handled = self.told;
    }

    /// The Final of the Interest `id` came from this gateway: whether it answers the last question.
    /// The Final of an earlier one says less than the last one's will, and is not waited on.
    pub fn answer(&mut self, id: u64) -> bool {
        let answers = self.handled != self.asked && self.question == id;
        if answers {
            self.handled = self.asked;
        }
        answers
    }

    /// Whether the declarations of this gateway's link wait.
    pub fn waits(&self) -> bool {
        self.waits != 0
    }

    /// Whether the declarations of this gateway's link wait for `other`: it was told of the link and
    /// has not handled it.
    pub fn waits_for(&self, other: &Self) -> bool {
        self.waits() && other.told >= self.waits && other.handled < self.waits
    }

    /// The declarations of this gateway's link wait no more.
    pub fn go_on(&mut self) {
        self.waits = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::HandledLists;

    /// The declarations of a new link wait for each older gateway until it answers the question
    /// behind the list that names the link, and for no newer one. Turned red by a Final of an
    /// earlier question taken for the last one's, or by a link that waits for one after it.
    #[test]
    fn a_new_link_waits_for_each_older_gateway_to_answer_behind_its_list() {
        let mut first = HandledLists::of_new(1);
        let mut second = HandledLists::of_new(2);
        first.tell(2);
        assert!(first.owes_question());
        assert!(second.waits_for(&first), "told, and asked nothing yet");
        first.ask(7);
        assert!(!first.owes_question());
        assert!(second.waits_for(&first), "asked, and no answer yet");
        assert!(!first.answer(6), "another Interest's Final");
        assert!(second.waits_for(&first));

        let third = HandledLists::of_new(3);
        first.tell(3);
        second.tell(3);
        assert!(!second.waits_for(&third), "a newer link");
        first.ask(8);
        assert!(!first.answer(7), "not the last question's");
        assert!(second.waits_for(&first) && third.waits_for(&first));
        assert!(first.answer(8));
        assert!(!first.answer(8), "answered once");
        assert!(!second.waits_for(&first) && !third.waits_for(&first));
        assert!(third.waits_for(&second), "each older gateway is its own");
        second.give_up();
        assert!(!third.waits_for(&second), "nothing waits for one not asked");
        second.go_on();
        assert!(!second.waits());
    }
}
