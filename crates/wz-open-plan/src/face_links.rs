// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How many links to one peer a face of this build holds, judged where a count is stated.
//!
//! A face's snapshot holds its links in place, [`FACE_LINKS`] of them, so a session that held
//! more would be watched with some of its links left out. Every door a count comes in by judges it
//! here, the open of a document (`OpenRefusal::LinksPastBuild` with `open-plan`) and an engine's
//! own setting of it alike, so the refusal is the same wherever it is stated. The tokio runtime
//! re-exports it at `face_links`.

use core::fmt;
use wz_session_core::face::FACE_LINKS;

/// The key a count of links to one peer is stated by, as a zenoh user writes it.
pub const MAX_LINKS_KEY: &str = "transport/unicast/max_links";

/// `transport/unicast/max_links` states more links to one peer than a face of this build holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinksPastFace {
    /// The links the count states.
    pub stated: usize,
    /// The links a face of this build holds ([`FACE_LINKS`]).
    pub held: usize,
}

impl fmt::Display for LinksPastFace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{MAX_LINKS_KEY} states {} links to one peer, and a face of this build holds {}: \
             raise CONFIG_WZ_LIMIT_MAX_FACE_LINKS",
            self.stated, self.held
        )
    }
}

/// Take `max_links` links to one peer if a face of this build holds that many, else refuse it.
pub const fn admit_max_links(max_links: usize) -> Result<usize, LinksPastFace> {
    if max_links > FACE_LINKS {
        Err(LinksPastFace {
            stated: max_links,
            held: FACE_LINKS,
        })
    } else {
        Ok(max_links)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The links a face holds are taken, one past them refused with both counts, and the refusal
    /// says which key and which limit to raise. Red when the comparison admits one past the
    /// face, or the text stops naming the key or the limit.
    #[test]
    fn a_count_past_the_links_a_face_holds_is_refused() {
        assert_eq!(admit_max_links(1), Ok(1));
        assert_eq!(admit_max_links(FACE_LINKS), Ok(FACE_LINKS));
        let past = admit_max_links(FACE_LINKS + 1).expect_err("one past the face");
        assert_eq!(
            past,
            LinksPastFace {
                stated: FACE_LINKS + 1,
                held: FACE_LINKS
            }
        );
        let text = past.to_string();
        assert!(text.starts_with(MAX_LINKS_KEY), "{text}");
        assert!(
            text.ends_with("raise CONFIG_WZ_LIMIT_MAX_FACE_LINKS"),
            "{text}"
        );
    }
}
