// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one undeclaration ([`SessionTables::undeclare`]) named by a kind's own handle, for the
//! tables' tests: what each answers is the going it answered, its callback of the kind asked.

use super::{
    DeclaredKind, DeclaredRow, DeclaredTable, EntityId, Going, Handle, KeyexprGone,
    LivelinessSubscriberHandle, MatchingListenerHandle, QueryableHandle, Retracting, RowCallbacks,
    RowGone, SessionTables, Storage, SubscriberHandle, TakenRow, TokenHandle, WriteFilterHandle,
};

/// What the one undeclaration made of a row that stood, for a test that keeps it.
pub(crate) enum Undone<T, K> {
    /// The row went.
    Gone(RowGone<T, K>),
    /// The row is a write filter a matching listener is declared on, which goes first.
    Watched(MatchingListenerHandle),
}

/// An entity that went.
pub(crate) struct Went<T, K> {
    /// The id its retraction names.
    pub(crate) id: EntityId,
    /// Its callback; `None` while a call of it runs.
    pub(crate) taken: Option<T>,
    /// The one declaration it held ([`super::EntityKey::holds`]), where it held it last.
    pub(crate) key: Option<KeyexprGone>,
    /// The facts its retraction is told by.
    pub(crate) retraction: Option<Retracting<K>>,
    /// The id of the Interest that ended with it.
    pub(crate) interest_final: Option<EntityId>,
}

/// A write filter that went.
#[derive(Debug)]
pub(crate) struct FilterWent {
    /// The id of the Interest it held last.
    pub(crate) interest_final: Option<EntityId>,
    /// The id the groups were asked by.
    pub(crate) asked_groups: Option<EntityId>,
    /// The declaration its key was named by, where it held it last.
    pub(crate) keyexpr: Option<KeyexprGone>,
}

impl<F: RowCallbacks, P: Storage> SessionTables<F, P> {
    /// [`SessionTables::undeclare`], what went moved out of the place it was written at.
    pub(crate) fn undone(
        &mut self,
        row: DeclaredRow,
        word: Option<u64>,
        going: Going<'_>,
        joins: bool,
    ) -> Option<Undone<TakenRow<F>, P::Key>> {
        let mut gone = RowGone::of(row);
        Some(match self.undeclare(row, word, going, joins, &mut gone)? {
            Ok(()) => Undone::Gone(gone),
            Err(listener) => Undone::Watched(listener),
        })
    }

    /// Undeclare the entity `row` names; `None` for a row of no entity.
    pub(crate) fn undeclare_entity(
        &mut self,
        row: DeclaredRow,
    ) -> Option<Went<TakenRow<F>, P::Key>> {
        row.table.listener()?;
        let Some(Undone::Gone(gone)) = self.undone(row, None, Going::Told, false) else {
            return None;
        };
        Some(Went {
            id: gone.id,
            taken: gone.taken,
            key: gone.key,
            retraction: gone.facts,
            interest_final: (gone.row.table == DeclaredTable::Interests && gone.tells)
                .then_some(gone.id),
        })
    }

    /// Undeclare the entity `handle` names, its callback read by `kind`.
    fn undeclare_kind<K: DeclaredKind, T>(
        &mut self,
        handle: Handle<K>,
        kind: impl FnOnce(TakenRow<F>) -> Option<T>,
    ) -> Option<Went<T, P::Key>> {
        let went = self.undeclare_entity(DeclaredRow::of(handle))?;
        let taken = went
            .taken
            .map(|taken| kind(taken).expect("the callback is of the kind its handle names"));
        Some(Went {
            id: went.id,
            taken,
            key: went.key,
            retraction: went.retraction,
            interest_final: went.interest_final,
        })
    }

    /// Undeclare the subscriber `handle` names.
    pub(crate) fn undeclare_subscriber(
        &mut self,
        handle: SubscriberHandle,
    ) -> Option<Went<F::Subscriber, P::Key>> {
        self.undeclare_kind(handle, |taken| match taken {
            TakenRow::Subscriber(callback) => Some(callback),
            _ => None,
        })
    }

    /// Undeclare the queryable `handle` names.
    pub(crate) fn undeclare_queryable(
        &mut self,
        handle: QueryableHandle,
    ) -> Option<Went<F::Queryable, P::Key>> {
        self.undeclare_kind(handle, |taken| match taken {
            TakenRow::Queryable(callback) => Some(callback),
            _ => None,
        })
    }

    /// Undeclare the token `handle` names.
    pub(crate) fn undeclare_token(&mut self, handle: TokenHandle) -> Option<Went<(), P::Key>> {
        self.undeclare_kind(handle, |taken| {
            matches!(taken, TakenRow::Token).then_some(())
        })
    }

    /// Undeclare the liveliness subscriber `handle` names.
    pub(crate) fn undeclare_liveliness_subscriber(
        &mut self,
        handle: LivelinessSubscriberHandle,
    ) -> Option<Went<F::LivelinessSubscriber, P::Key>> {
        self.undeclare_kind(handle, |taken| match taken {
            TakenRow::LivelinessSubscriber(callback) => Some(callback),
            _ => None,
        })
    }

    /// Undeclare the matching listener `handle` names.
    pub(crate) fn undeclare_matching_listener(
        &mut self,
        handle: MatchingListenerHandle,
    ) -> Option<Went<F::Matching, P::Key>> {
        self.undeclare_kind(handle, |taken| match taken {
            TakenRow::Matching(callback) => Some(callback),
            _ => None,
        })
    }

    /// Undeclare the write filter `handle` names alone; `None` while a listener is on it.
    pub(crate) fn undeclare_filter_alone(
        &mut self,
        handle: WriteFilterHandle,
    ) -> Option<FilterWent> {
        let Some(Undone::Gone(gone)) =
            self.undone(DeclaredRow::of(handle), None, Going::Told, false)
        else {
            return None;
        };
        Some(FilterWent {
            interest_final: gone.tells.then_some(gone.id),
            asked_groups: gone.asked_groups.then_some(gone.id),
            keyexpr: gone.key,
        })
    }

    /// Undeclare the write filter `handle` names once each listener on it went, as the engine
    /// does: `each` is handed each listener's handle and its callback, `None` while a call of it
    /// runs.
    pub(crate) fn undeclare_write_filter(
        &mut self,
        handle: WriteFilterHandle,
        mut each: impl FnMut(MatchingListenerHandle, Option<F::Matching>),
    ) -> Option<FilterWent> {
        while let Some(listener) = self.listener_on(handle) {
            each(listener, self.undeclare_matching_listener(listener)?.taken);
        }
        self.undeclare_filter_alone(handle)
    }
}
