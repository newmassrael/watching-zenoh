// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the port rows of a session's listen list share their budget of handshakes with: a fact of
//! the endpoints' rows, which the transport owns, read by an engine where it takes a link off a
//! port. A listener entry is one or more consecutive rows; in a build with `listen-set` an entry
//! may state a budget of its own, which the links taken on its rows count against and no other link
//! does. Every row of an entry that states none takes from the session's `accept_pending`, as
//! zenoh's listeners share the one count of its manager
//! (`io/zenoh-transport/src/unicast/manager.rs` @
//! `if incoming_counter.load(SeqCst) >= self.config.unicast.accept_pending {`). A build without
//! `listen-set` holds no byte of it, and every port takes from the session's.

#[cfg(feature = "listen-set")]
use crate::caps::MAX_ADMIN_LOCATORS;

/// The share of one port row: the row of the first address of its listener entry, and the
/// handshakes the entry admits at once, 0 for an entry that takes from the session's
/// `accept_pending`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListenShare {
    /// The row of the first address of the row's entry.
    pub entry: u8,
    /// The handshakes of links taken on the entry's rows admitted at once; 0 takes from the
    /// session's.
    pub accept_pending: u16,
}

/// The share of each port row, in the order of the session's listen list: a row past those
/// stated, and every row of a session that states none, takes from the session's
/// `accept_pending` (the default).
#[cfg(feature = "listen-set")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListenShares {
    rows: [ListenShare; MAX_ADMIN_LOCATORS],
}

/// [`ListenShares`] of a build without `listen-set`: every port takes from the session's.
#[cfg(not(feature = "listen-set"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListenShares;

#[cfg(feature = "listen-set")]
impl Default for ListenShares {
    fn default() -> Self {
        Self {
            rows: [ListenShare::default(); MAX_ADMIN_LOCATORS],
        }
    }
}

#[cfg(feature = "listen-set")]
impl ListenShares {
    /// The shares `rows` states, row by row from the first: `None` for more rows than a session
    /// listens on (`MAX_ADMIN_LOCATORS`), and for a row whose entry is no row before it or itself,
    /// or states another budget than its entry's first row, so an entry is its rows in one run.
    pub fn of(rows: &[ListenShare]) -> Option<Self> {
        let mut shares = Self::default();
        if rows.len() > shares.rows.len() {
            return None;
        }
        for (at, share) in rows.iter().enumerate() {
            let entry = usize::from(share.entry);
            let first = if entry == at {
                share
            } else {
                rows.get(entry).filter(|_| entry < at)?
            };
            if first.entry != share.entry || first.accept_pending != share.accept_pending {
                return None;
            }
            *shares.rows.get_mut(at)? = *share;
        }
        Some(shares)
    }

    /// The share of the port in `row`: the session's for a row no entry states a budget of.
    pub fn share(&self, row: usize) -> ListenShare {
        self.rows
            .get(row)
            .copied()
            .filter(|share| share.accept_pending != 0)
            .unwrap_or_default()
    }

    /// Whether an entry states a budget of its own: with none, every port takes from the
    /// session's, and nothing is counted apart.
    pub fn states_any(&self) -> bool {
        self.rows.iter().any(|share| share.accept_pending != 0)
    }

    /// The shares of the rows `kept` names of these, in its order, each named by its place there:
    /// the rows an open binds of a list whose other addresses it passed over. An entry is named
    /// by the first of its rows kept, and a row that states no budget takes from the session's.
    /// `None` for a row past those a session listens on, or more rows than that.
    pub fn kept(&self, kept: impl IntoIterator<Item = usize>) -> Option<Self> {
        let mut shares = Self::default();
        // The place each entry's first kept row takes, by the row of the entry's first address.
        let mut first = [None::<u8>; MAX_ADMIN_LOCATORS];
        for (at, row) in kept.into_iter().enumerate() {
            let place = u8::try_from(at).ok()?;
            let stated = *self.rows.get(row)?;
            let entry = if stated.accept_pending == 0 {
                place
            } else {
                *first
                    .get_mut(usize::from(stated.entry))?
                    .get_or_insert(place)
            };
            *shares.rows.get_mut(at)? = ListenShare {
                entry,
                accept_pending: stated.accept_pending,
            };
        }
        Some(shares)
    }
}

#[cfg(all(test, feature = "listen-set"))]
mod tests {
    use super::*;

    fn share(entry: u8, accept_pending: u16) -> ListenShare {
        ListenShare {
            entry,
            accept_pending,
        }
    }

    /// The shares an entry of two rows and one of a row state are read row by row, a row past
    /// them taking from the session's; a session that states none counts nothing apart. Turned
    /// red by a share read off another row, or by `states_any` reading a row that states none.
    #[test]
    fn each_row_reads_its_entrys_share_and_a_row_past_them_the_sessions() {
        let shares = ListenShares::of(&[share(0, 2), share(0, 2), share(2, 1)])
            .expect("an entry of two rows and one of one");
        assert!(shares.states_any());
        assert_eq!(shares.share(0), share(0, 2));
        assert_eq!(shares.share(1), share(0, 2), "the entry's second address");
        assert_eq!(shares.share(2), share(2, 1));
        assert_eq!(shares.share(3), ListenShare::default(), "a row past them");
        assert_eq!(shares.share(usize::MAX), ListenShare::default());

        let none = ListenShares::of(&[share(0, 0), share(1, 0)]).expect("two rows of their own");
        assert!(!none.states_any(), "no entry states a budget");
        assert_eq!(
            none.share(1),
            ListenShare::default(),
            "a row that states no budget takes the session's"
        );
    }

    /// The rows an open keeps of a list keep their entries' budgets, each entry named by the first
    /// of its rows kept, whichever of its addresses was passed over. Turned red by an entry still
    /// named by a row passed over, or a budget read off another row.
    #[test]
    fn the_rows_kept_keep_their_entrys_budget_named_by_its_first_row_kept() {
        let list = ListenShares::of(&[share(0, 2), share(0, 2), share(2, 0), share(3, 1)])
            .expect("an entry of two rows, one of the session's and one of a budget");
        let first_passed = list.kept([1, 2, 3]).expect("three rows kept");
        assert_eq!(
            first_passed.share(0),
            share(0, 2),
            "named by its second address"
        );
        assert_eq!(
            first_passed.share(1),
            ListenShare::default(),
            "the session's"
        );
        assert_eq!(first_passed.share(2), share(2, 1));
        assert_eq!(
            first_passed.share(3),
            ListenShare::default(),
            "a row past them"
        );
        assert_eq!(
            Some(first_passed),
            ListenShares::of(&[share(0, 2), share(1, 0), share(2, 1)]),
            "the shares are an entry each"
        );
        let middle_passed = list.kept([0, 1, 3]).expect("three rows kept");
        assert_eq!(middle_passed.share(1), share(0, 2));
        assert_eq!(middle_passed.share(2), share(2, 1));
        assert_eq!(list.kept([]), Some(ListenShares::default()), "no row kept");
    }

    /// A row past those a session listens on, and more rows than that, are refused. CONTROL:
    /// every row a session listens on kept.
    #[test]
    fn rows_kept_past_a_sessions_rows_are_refused() {
        let list = ListenShares::default();
        assert!(list.kept(0..MAX_ADMIN_LOCATORS).is_some(), "CONTROL");
        assert_eq!(list.kept([MAX_ADMIN_LOCATORS]), None);
        assert_eq!(list.kept((0..MAX_ADMIN_LOCATORS).chain([0])), None);
    }

    /// Rows that are no listener entry are refused: an entry named after its row, a row of an
    /// entry that states another budget, and more rows than a session listens on. CONTROL: the
    /// same rows read as entries.
    #[test]
    fn rows_that_are_no_entry_are_refused() {
        assert!(
            ListenShares::of(&[share(0, 1), share(0, 1)]).is_some(),
            "CONTROL: one entry of two rows"
        );
        assert_eq!(
            ListenShares::of(&[share(1, 1), share(1, 1)]),
            None,
            "an entry ahead"
        );
        assert_eq!(
            ListenShares::of(&[share(0, 1), share(0, 2)]),
            None,
            "a row of another budget than its entry's"
        );
        let past = [share(0, 0); MAX_ADMIN_LOCATORS + 1];
        assert_eq!(ListenShares::of(&past[..MAX_ADMIN_LOCATORS + 1]), None);
        assert!(
            ListenShares::of(&past[..MAX_ADMIN_LOCATORS]).is_some(),
            "CONTROL: one entry of every row a session listens on"
        );
    }
}
