// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Offering a publish again when no link had room: the part of the `publisher-admission-retry`
//! policy that every engine shares.
//!
//! # The decision
//!
//! A publish sent to several links is offered to each of them, and a link whose queue is full
//! makes the sender wait for room and then, for a droppable message, drop it and still report
//! success. The caller cannot tell a frame that was queued from one that was dropped, and cannot
//! ask for the drop to be avoided. [`crate::admission_retry::AdmissionRetry`] is what a publish
//! states to ask: how many further passes it may make and how long to wait between them. It is
//! a value of the publish, like its locality, so an engine applies it where it already fans the
//! publish out.
//!
//! # What a retry does
//!
//! The first pass offers the frame to every link it may use without waiting for room. When at
//! least one link had no room, the sender waits
//! [`crate::admission_retry::AdmissionRetry::delay_us`] and offers the frame again to the links
//! that had no room and to no other, up to [`crate::admission_retry::AdmissionRetry::attempts`]
//! further passes. Each link is judged on its own, as upstream's router sends each face its own
//! push and judges congestion on that face's queue alone
//! (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
//! `if dst_face.primitives.send_push(msg, reliability) {`): a link that took the frame is not
//! offered it again, so none gets it twice, and it does not end the retry of a link that had no
//! room. A link that still found no room on the last pass has not been sent the frame, and the
//! session stays open. The count is the whole bound: no deadline of the call is made of the count
//! and the delay, so the time the passes themselves take cuts none of them. A publish no link took
//! on any pass ends as [`crate::admission_retry::AfterPass::NoneTook`], which an engine answers
//! as a publish that was not sent. This module holds only the rules; the engine that holds the
//! links applies them.
//!
//! # The default is no retry
//!
//! `None` is a publish that waits for room as upstream's does, and it is the only one a session
//! without the policy has. A call that states a retry on such a session is refused by
//! [`crate::admission_retry::admit_by`] with a reason, not ignored. A retry of no attempts is no
//! retry, so none is built. One of no delay gives the processor up once before each further pass
//! and sleeps before none.

use core::num::NonZeroU32;

/// Why a retry could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionRetryError {
    /// The retry allows no further pass, which is no retry.
    ZeroAttempts,
    /// The build's `publisher-admission-retry` policy is off, so no publish may state a retry.
    PolicyOff,
}

impl core::fmt::Display for AdmissionRetryError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::ZeroAttempts => f.write_str("an admission retry must allow at least one pass"),
            Self::PolicyOff => f.write_str(
                "this build does not let a publish state a retry for a link with no room \
                 (policy publisher-admission-retry is off)",
            ),
        }
    }
}

impl core::error::Error for AdmissionRetryError {}

/// A bounded retry a publish states for the case where no link had room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdmissionRetry {
    /// How many further passes follow the first one.
    pub attempts: NonZeroU32,
    /// How long to wait before each further pass, in microseconds; zero gives the processor up
    /// once and sleeps not at all.
    pub delay_us: u32,
}

impl AdmissionRetry {
    /// A retry of `attempts` further passes with `delay_us` between them. Refused for no
    /// attempts, which is no retry.
    pub const fn new(attempts: u32, delay_us: u32) -> Result<Self, AdmissionRetryError> {
        match NonZeroU32::new(attempts) {
            Some(attempts) => Ok(Self { attempts, delay_us }),
            None => Err(AdmissionRetryError::ZeroAttempts),
        }
    }
}

/// `retry` admitted by a policy that is `enabled`, or the reason it is not: no retry is always
/// admitted, and a retry only when the policy is on.
pub const fn admit(
    retry: Option<AdmissionRetry>,
    enabled: bool,
) -> Result<(), AdmissionRetryError> {
    if retry.is_none() || enabled {
        Ok(())
    } else {
        Err(AdmissionRetryError::PolicyOff)
    }
}

/// What one link made of a pass's offer of a retried publish, as [`RetryPasses::note`] is told
/// it. A link that took no part (down, or never told the key) is not noted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offered {
    /// The link queued the frame.
    Took,
    /// The link had no room for the frame, and was not waited on.
    NoRoom,
}

/// What follows a pass of a retried publish ([`RetryPasses::after_pass`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterPass {
    /// Wait so many microseconds, for zero giving the processor up once, and offer the frame again
    /// to the links that had no room.
    Again(u32),
    /// The publish ended: a link took the frame, or none lacked room for it.
    Ended,
    /// The publish ended with a link still out of room and no link having taken the frame on any
    /// pass: it was sent on none.
    NoneTook,
}

/// The passes of one retried publish, the rule every engine makes them by: the engine offers the
/// frame to the links of a pass, notes what each made of it ([`Self::note`]), and asks after the
/// pass whether to wait and offer it again ([`Self::after_pass`]). The next pass offers the
/// frame to the links that had no room in this one and to no other, which the engine keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPasses {
    delay_us: u32,
    left: u32,
    no_room: bool,
    took: bool,
}

impl RetryPasses {
    /// The passes `retry` allows, before the first.
    pub const fn of(retry: AdmissionRetry) -> Self {
        Self {
            delay_us: retry.delay_us,
            left: retry.attempts.get(),
            no_room: false,
            took: false,
        }
    }

    /// Note what one link made of this pass's offer.
    pub fn note(&mut self, offered: Offered) {
        match offered {
            // A link that took the frame is out of the next pass, which the engine keeps, and
            // asks nothing of the others'.
            Offered::Took => self.took = true,
            Offered::NoRoom => self.no_room = true,
        }
    }

    /// After a pass: what follows it. The publish ends when no link had no room, whatever the
    /// others did, and when no further pass is left; once it has ended it stays ended. That a
    /// link had no room is cleared for the next pass, and that one took the frame is kept.
    pub fn after_pass(&mut self) -> AfterPass {
        let wants_again = self.no_room;
        self.no_room = false;
        match self.left.checked_sub(1) {
            Some(left) if wants_again => {
                self.left = left;
                AfterPass::Again(self.delay_us)
            }
            _ => {
                self.left = 0;
                if wants_again && !self.took {
                    AfterPass::NoneTook
                } else {
                    AfterPass::Ended
                }
            }
        }
    }
}

/// [`admit`] by the `publisher-admission-retry` policy of `policy`, the snapshot of the session
/// the publish is made on: the call an entry point that holds that snapshot makes.
pub const fn admit_by(
    retry: Option<AdmissionRetry>,
    policy: &crate::policy::SessionPolicy,
) -> Result<(), AdmissionRetryError> {
    admit(retry, policy.publisher_admission_retry())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retry(attempts: u32, delay_us: u32) -> AdmissionRetry {
        AdmissionRetry::new(attempts, delay_us).expect("a retry of at least one further pass")
    }

    /// A retry holds every count but none and every delay, a delay of none included. Turned red by
    /// a member narrowed, or by a zero delay refused.
    #[test]
    fn a_retry_needs_attempts_and_takes_every_delay() {
        for delay_us in [0, 10, u32::MAX] {
            assert_eq!(
                AdmissionRetry::new(0, delay_us),
                Err(AdmissionRetryError::ZeroAttempts)
            );
        }
        for (attempts, delay_us) in [(1, 0), (3, 999), (256, 65_536), (u32::MAX, u32::MAX)] {
            let built = retry(attempts, delay_us);
            assert_eq!((built.attempts.get(), built.delay_us), (attempts, delay_us));
        }
    }

    #[test]
    fn no_retry_is_admitted_whatever_the_policy() {
        assert_eq!(admit(None, false), Ok(()));
        assert_eq!(admit(None, true), Ok(()));
        assert_eq!(
            admit_by(None, &crate::policy::SessionPolicy::defaults()),
            Ok(())
        );
    }

    #[test]
    fn a_retry_needs_the_policy_on() {
        let stated = Some(retry(2, 5));
        assert_eq!(admit(stated, false), Err(AdmissionRetryError::PolicyOff));
        assert_eq!(admit(stated, true), Ok(()));
        let defaults = crate::policy::SessionPolicy::defaults();
        assert_eq!(
            admit_by(stated, &defaults).is_ok(),
            defaults.publisher_admission_retry()
        );
    }

    /// The snapshot a retry is asked with decides, not the build: a snapshot that selected the
    /// policy admits it and one that left it off refuses it.
    #[test]
    fn a_retry_is_admitted_by_the_snapshot_it_is_asked_with() {
        use crate::policy::{PublisherAdmissionRetry, SessionPolicy};
        use crate::policy_binding::PolicyValue;
        let stated = Some(retry(2, 5));
        assert_eq!(admit_by(None, &SessionPolicy::defaults()), Ok(()));
        if PublisherAdmissionRetry::DOMAIN.is_singleton() {
            return;
        }
        let mut on = SessionPolicy::defaults();
        on.select_publisher_admission_retry(PublisherAdmissionRetry::On)
            .expect("the domain holds both values");
        let mut off = on;
        off.select_publisher_admission_retry(PublisherAdmissionRetry::Off)
            .expect("the domain holds both values");
        assert_eq!(admit_by(stated, &on), Ok(()));
        assert_eq!(admit_by(stated, &off), Err(AdmissionRetryError::PolicyOff));
    }

    /// A link that took the frame does not end the retry of one that had no room in the same
    /// pass: each link is judged on its own. Turned red by a rule that ends the publish once any
    /// link took the frame (`RetryPasses::after_pass`).
    #[test]
    fn a_link_that_took_the_frame_does_not_end_the_retry_of_one_with_no_room() {
        let mut passes = RetryPasses::of(retry(1, 7));
        passes.note(Offered::NoRoom);
        passes.note(Offered::Took);
        assert_eq!(passes.after_pass(), AfterPass::Again(7));
        passes.note(Offered::NoRoom);
        assert_eq!(
            passes.after_pass(),
            AfterPass::Ended,
            "no further pass is left, and a link took it on the first"
        );
        passes.note(Offered::NoRoom);
        assert_eq!(
            passes.after_pass(),
            AfterPass::Ended,
            "an ended publish stays ended"
        );
    }

    /// Passes in which no link had room wait the delay before each further pass, as many times
    /// as the retry allows, a count past a byte among them, and end sent on none. Turned red by an
    /// off-by-one in the passes left, a count cut to fewer bits, a rule that forgets a pass's
    /// notes, or an end that reads as sent.
    #[test]
    fn passes_with_no_room_anywhere_wait_the_delay_attempts_times_and_end_sent_on_none() {
        for attempts in [3, 300] {
            let mut passes = RetryPasses::of(retry(attempts, 7));
            let mut waits = 0;
            let end = loop {
                passes.note(Offered::NoRoom);
                match passes.after_pass() {
                    AfterPass::Again(delay) => {
                        assert_eq!(delay, 7);
                        waits += 1;
                    }
                    end => break end,
                }
            };
            assert_eq!((waits, end), (attempts, AfterPass::NoneTook));
        }
        // A pass that finds room after some waits ends the publish.
        let mut found = RetryPasses::of(retry(3, 0));
        found.note(Offered::NoRoom);
        assert_eq!(found.after_pass(), AfterPass::Again(0));
        found.note(Offered::Took);
        assert_eq!(found.after_pass(), AfterPass::Ended);
    }

    /// A pass in which no link had no room (none took part, or each failed otherwise) has nothing
    /// to offer again. Turned red by a rule that waits for a pass with no link to ask, or that
    /// reads a publish with no link as one no link had room for.
    #[test]
    fn a_pass_with_no_link_out_of_room_ends_the_publish() {
        let mut passes = RetryPasses::of(retry(3, 7));
        assert_eq!(passes.after_pass(), AfterPass::Ended);
    }

    #[test]
    fn every_refusal_says_what_it_is() {
        use core::fmt::Write as _;

        struct Sink(usize);
        impl core::fmt::Write for Sink {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                self.0 += s.len();
                Ok(())
            }
        }
        for error in [
            AdmissionRetryError::ZeroAttempts,
            AdmissionRetryError::PolicyOff,
        ] {
            let mut sink = Sink(0);
            write!(sink, "{error}").expect("a sink does not fail");
            assert!(sink.0 > 0, "{error:?} has a message");
        }
        let as_error: &dyn core::error::Error = &AdmissionRetryError::PolicyOff;
        assert!(as_error.source().is_none());
    }
}
