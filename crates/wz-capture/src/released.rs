// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one list lets go of when a release of containers reaches it, as a
//! receipt the caller has to fold into the release's account.
//!
//! [`crate::Dissection::release_containers`] takes from the front of every list
//! the dissection keeps. Each list counts what it let go of where it lets go of
//! it and hands the count up in a [`Released`]; the one call adds every receipt
//! to the [`ContainersReleased`] the retention document renders under
//! `released_with_containers`. The receipt is `#[must_use]`, and one that
//! counted something and is dropped without being folded fails a debug build
//! where it is dropped, as the flow table's `Exiting` does: a list that lets go
//! of more than the account says cannot be written without a test seeing it.

use crate::ContainersReleased;

/// What one list let go of in a release, until it is folded into the account.
///
/// Built only by the counting constructors, so a figure enters a receipt where
/// the list took it out, and left only by [`ContainersReleased::fold`], by
/// [`Self::absorb`] into another receipt, or by
/// [`Self::behind_dropped_messages`] where a ceiling, not a release, took the
/// messages the figures went behind.
#[must_use = "a release receipt must be folded into the release's account \
              (`ContainersReleased::fold`), or what it counted is left out of it"]
#[derive(Debug, Default)]
pub(crate) struct Released(ContainersReleased);

impl Released {
    /// Decoded transport messages let go of.
    pub(crate) fn of_messages(messages: u64) -> Self {
        Self(ContainersReleased {
            messages,
            ..ContainersReleased::default()
        })
    }

    /// Scouting datagrams let go of.
    pub(crate) fn of_scouting(scouting: u64) -> Self {
        Self(ContainersReleased {
            scouting,
            ..ContainersReleased::default()
        })
    }

    /// Segments a TCP stream held behind a gap, let go of with the `bytes` they
    /// carried.
    pub(crate) fn of_segments(segments: u64, bytes: u64) -> Self {
        Self(ContainersReleased {
            segments,
            segment_bytes: bytes,
            ..ContainersReleased::default()
        })
    }

    /// Encrypted records kept for a decryptor, let go of.
    pub(crate) fn of_records(records: u64) -> Self {
        Self(ContainersReleased {
            records,
            ..ContainersReleased::default()
        })
    }

    /// Reassembled TCP stream bytes let go of.
    pub(crate) fn of_stream_bytes(bytes: u64) -> Self {
        Self(ContainersReleased {
            stream_bytes: bytes,
            ..ContainersReleased::default()
        })
    }

    /// Plaintext a decrypted or recovered stream kept, let go of.
    pub(crate) fn of_plaintext(bytes: u64) -> Self {
        Self(ContainersReleased {
            plaintext_bytes: bytes,
            ..ContainersReleased::default()
        })
    }

    /// Add what `other` counted to this receipt, consuming it.
    pub(crate) fn absorb(&mut self, mut other: Released) {
        self.0 = self.0.plus(other.take());
    }

    /// Consume a receipt whose figures went behind messages a CEILING took:
    /// the stream bytes and plaintext only those messages read, given up after
    /// them. The messages are counted as dropped where the ceiling took them,
    /// and the bytes behind them are not a second loss and not a release of
    /// containers, so nothing here is added to either account.
    pub(crate) fn behind_dropped_messages(mut self) {
        self.take();
    }

    fn take(&mut self) -> ContainersReleased {
        core::mem::take(&mut self.0)
    }
}

impl Drop for Released {
    fn drop(&mut self) {
        // `#[must_use]` catches the receipt being ignored outright; this catches
        // it being bound and then dropped. Debug-only, for the reason
        // `Exiting`'s drop gives: a release build of this library must not
        // abort over a counter, and every gate that reads this crate runs in
        // debug.
        debug_assert!(
            self.0 == ContainersReleased::default(),
            "a release receipt was dropped without being folded into the \
             release's account: {:?}",
            self.0
        );
    }
}

impl ContainersReleased {
    /// Add what `receipt` counted to this account, consuming it.
    pub(crate) fn fold(&mut self, mut receipt: Released) {
        *self = self.plus(receipt.take());
    }

    /// Both accounts together, figure by figure.
    pub(crate) fn plus(self, other: Self) -> Self {
        Self {
            containers: self.containers + other.containers,
            messages: self.messages + other.messages,
            scouting: self.scouting + other.scouting,
            segments: self.segments + other.segments,
            segment_bytes: self.segment_bytes + other.segment_bytes,
            records: self.records + other.records,
            stream_bytes: self.stream_bytes + other.stream_bytes,
            plaintext_bytes: self.plaintext_bytes + other.plaintext_bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every constructor counts into its own figure, receipts absorbed into one
    /// another add up, and folding adds the whole receipt to the account it is
    /// folded into, beside what the account already held.
    #[test]
    fn a_receipt_counts_each_figure_and_folds_whole_into_the_account() {
        let mut went = Released::of_messages(3);
        went.absorb(Released::of_scouting(2));
        went.absorb(Released::of_segments(4, 40));
        went.absorb(Released::of_records(5));
        went.absorb(Released::of_stream_bytes(600));
        went.absorb(Released::of_plaintext(70));
        went.absorb(Released::of_messages(1));
        let mut account = ContainersReleased {
            containers: 2,
            messages: 10,
            ..ContainersReleased::default()
        };
        account.fold(went);
        assert_eq!(
            account,
            ContainersReleased {
                containers: 2,
                messages: 14,
                scouting: 2,
                segments: 4,
                segment_bytes: 40,
                records: 5,
                stream_bytes: 600,
                plaintext_bytes: 70,
            }
        );
    }

    /// A receipt that counted nothing owes nothing and drops quietly, and one a
    /// ceiling's release made is consumed without moving any account.
    #[test]
    fn an_empty_receipt_and_one_behind_dropped_messages_leave_quietly() {
        drop(Released::default());
        drop(Released::of_stream_bytes(0));
        Released::of_plaintext(12).behind_dropped_messages();
    }

    /// A receipt that counted something and is dropped unfolded is the defect
    /// the type exists for, and a debug build says so where it happens.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "dropped without being folded")]
    fn a_receipt_dropped_unfolded_fails_a_debug_build() {
        let went = Released::of_segments(1, 3);
        drop(went);
    }
}
