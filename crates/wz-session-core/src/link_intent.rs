// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's machine asks of its link (open it, close it), recorded by the action bodies
//! as intents and carried out by the holder of the link after the step that recorded them, so no
//! step of the machine does the link's I/O.
//!
//! The machine's two link actions are duties of its document (`<sce:action effect="duty"/>`):
//! their bodies are wz's own, and they record the intent here; the holder that drives the machine
//! takes the intents after the step and carries each out on the link it holds, in the order a
//! link lives them.

use core::sync::atomic::Ordering;

use crate::runtime_cell::WordCell;

/// One thing a step asked of the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkIntent {
    /// Open the link: the entry of the machine's `LinkOpening`.
    Open,
    /// Close the link: its release, as the machine closes.
    Close,
}

impl LinkIntent {
    /// Every intent, in the order a link lives them.
    const IN_ORDER: [LinkIntent; 2] = [LinkIntent::Open, LinkIntent::Close];

    /// The intent's bit.
    const fn bit(self) -> u64 {
        match self {
            LinkIntent::Open => 1 << 0,
            LinkIntent::Close => 1 << 1,
        }
    }
}

/// The intents a link's steps recorded and its holder has not carried out yet, one bit each, in a
/// word of the runtime's. Recorded within a step and taken right after it, both on the thread that
/// drives the link's machine, so a load and a store are the whole of each.
pub struct LinkIntents<W: WordCell>(W);

impl<W: WordCell> Default for LinkIntents<W> {
    fn default() -> Self {
        Self(W::new(0))
    }
}

impl<W: WordCell> LinkIntents<W> {
    /// Record `intent`.
    pub fn record(&self, intent: LinkIntent) {
        let word = self.0.load(Ordering::Acquire);
        self.0.store(word | intent.bit(), Ordering::Release);
    }

    /// The intents recorded since the last take, cleared.
    pub fn take(&self) -> TakenIntents {
        let word = self.0.load(Ordering::Acquire);
        self.0.store(0, Ordering::Release);
        TakenIntents(word)
    }
}

/// What one [`LinkIntents::take`] found. The default is no intent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TakenIntents(u64);

impl TakenIntents {
    /// Whether `intent` was recorded.
    pub fn has(self, intent: LinkIntent) -> bool {
        self.0 & intent.bit() != 0
    }

    /// Whether no intent was recorded.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The intents recorded, in the order a link lives them: an open before a close.
    pub fn in_order(self) -> impl Iterator<Item = LinkIntent> {
        LinkIntent::IN_ORDER
            .into_iter()
            .filter(move |intent| self.has(*intent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    /// An intent recorded twice is carried out once, the take clears what it found, and the two
    /// come out in the order a link lives them whatever order they were recorded in. Turned red
    /// by a take that leaves the word, or by an order read off the recording.
    #[test]
    fn a_take_hands_each_intent_once_in_the_order_a_link_lives_them() {
        let intents = LinkIntents::<Cell<u64>>::default();
        assert!(intents.take().is_empty(), "nothing recorded");

        intents.record(LinkIntent::Close);
        intents.record(LinkIntent::Open);
        intents.record(LinkIntent::Close);
        let taken = intents.take();
        assert!(taken.has(LinkIntent::Open) && taken.has(LinkIntent::Close));
        let mut order = taken.in_order();
        assert_eq!(order.next(), Some(LinkIntent::Open));
        assert_eq!(order.next(), Some(LinkIntent::Close));
        assert_eq!(order.next(), None);

        assert!(intents.take().is_empty(), "the take cleared them");
        intents.record(LinkIntent::Open);
        let taken = intents.take();
        assert!(taken.has(LinkIntent::Open) && !taken.has(LinkIntent::Close));
    }
}
