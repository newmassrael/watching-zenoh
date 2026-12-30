//
// Copyright (c) 2024 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, files
// src/api/matching.rs and src/api/builders/matching_listener.rs
// (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). A partial derivative and a modified one:
// the shape of a listener, its builder and its undeclaration is upstream's matching listener's; what
// it is told, a declaration at a time, is wz's own and has no upstream counterpart.

//! The declaration watch: what the peers of a session's links declare and retract, told to the
//! program a declaration at a time, with the id each was declared under, its key and the peer.
//!
//! wz's own, beyond upstream's surface. Upstream's API tells a program none of it: a liveliness
//! subscriber names a token's key alone (`zenoh/src/api/liveliness.rs` @
//! `pub fn declare_subscriber<'b, TryIntoKeyExpr>(`), a matching listener whether anything
//! matches at all (`zenoh/src/api/publisher.rs` @
//! `pub fn matching_listener(&self) -> MatchingListenerBuilder<'_, DefaultHandler> {`), and the
//! admin space lists the entities a node holds when it is asked
//! (`zenoh/src/net/runtime/adminspace.rs` @ `add_handler!("subscriber", "**", subscribers_data);`).
//! The engine watches through the port's one door (`wz_capi_port::SessionApi::declare_decl_watch`),
//! which the C ABIs' declaration listeners are made over too.

use std::{
    fmt,
    future::{IntoFuture, Ready},
};

use tracing::error;
use zenoh_config::wrappers::ZenohId;
use zenoh_core::{Resolvable, Wait};
use zenoh_result::ZResult;

use super::{
    cancellation::SyncGroup,
    handlers::{Callback, CallbackParameter, DefaultHandler, IntoHandler},
    key_expr::KeyExpr,
    session::{Session, UndeclarableSealed, WeakSession},
};

/// The kind of entity a watch is told the declarations of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeclarationKind {
    /// The peers' subscribers.
    Subscriber,
    /// The peers' queryables.
    Queryable,
    /// The peers' liveliness tokens.
    Token,
}

/// One event a declaration watch is told.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeclarationEvent {
    /// A peer declared an entity under `id` on `key_expr`.
    Declared {
        /// The id the peer declared it under, which its retraction names again.
        id: u64,
        /// The key expression it was declared on.
        key_expr: String,
        /// The peer, as its link's handshake named it; `None` where the link no longer held an
        /// identity.
        peer: Option<ZenohId>,
        /// Whether the peer held it when the watch was declared, rather than declaring it after.
        initial: bool,
    },
    /// A peer retracted the entity it had declared under `id`.
    Undeclared {
        /// The id of the declaration retracted.
        id: u64,
        /// The key expression the declaration was made on, where the engine keeps a record of it;
        /// `None` where the retraction alone is known, as for a peer's tokens, whose retraction
        /// names no key on the wire.
        key_expr: Option<String>,
        /// As [`DeclarationEvent::Declared`]'s.
        peer: Option<ZenohId>,
    },
    /// A peer has sent every declaration it held when its link came up, so what follows is live:
    /// told by an engine built to tell it, once for each link's establishment.
    Synced {
        /// As [`DeclarationEvent::Declared`]'s.
        peer: Option<ZenohId>,
    },
    /// The watch does not know all the peers hold: the engine had no room for events the watch was
    /// owed, or none in its tables for a declaration of a peer's. Told ahead of the watch's next
    /// event, so a program that keeps a picture of what the peers hold knows that the picture is not
    /// whole.
    Lost {
        /// How many events were dropped since the watch was last told; with `initial`, at least how
        /// many declarations the peers hold that the engine does not.
        count: u64,
        /// Whether the watch was told all the engine holds of the peers' as it was declared, and the
        /// engine holds less than they do: a watch declared again is told the same.
        initial: bool,
    },
}

impl CallbackParameter for DeclarationEvent {
    type Message<'a> = Self;

    fn from_message(msg: Self::Message<'_>) -> Self {
        msg
    }
}

pub(crate) struct DeclarationWatchInner {
    pub(crate) session: WeakSession,
    /// The engine's word for the watch, which its retraction names.
    pub(crate) row: u64,
    pub(crate) undeclare_on_drop: bool,
}

impl fmt::Debug for DeclarationWatchInner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeclarationWatchInner")
            .field("row", &self.row)
            .field("undeclare_on_drop", &self.undeclare_on_drop)
            .finish()
    }
}

/// A watch of what the peers of a session's links declare and retract of one kind of entity,
/// standing until it is undeclared or dropped, or the session closes.
pub struct DeclarationWatch<Handler> {
    pub(crate) inner: DeclarationWatchInner,
    pub(crate) handler: Handler,
    pub(crate) callback_sync_group: SyncGroup,
}

impl<Handler> fmt::Debug for DeclarationWatch<Handler> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeclarationWatch")
            .field("inner", &self.inner)
            .field("handler", &"..")
            .finish()
    }
}

impl<Handler> DeclarationWatch<Handler> {
    /// Undeclare the watch: nothing is told to it after the undeclaration returns, but a call
    /// already under way on another thread, which the undeclaration waits for only when asked
    /// ([`DeclarationWatchUndeclaration::wait_callbacks`]).
    #[inline]
    pub fn undeclare(self) -> DeclarationWatchUndeclaration<Handler>
    where
        Handler: Send,
    {
        self.undeclare_inner(())
    }

    fn undeclare_impl(&mut self) -> ZResult<()> {
        // Cleared first, so a panic below does not undeclare the watch a second time on drop.
        self.inner.undeclare_on_drop = false;
        self.inner
            .session
            .undeclare_decl_watch_inner(self.inner.row)
    }

    /// The handler the watch's events go to.
    pub fn handler(&self) -> &Handler {
        &self.handler
    }

    /// The handler the watch's events go to, mutably.
    pub fn handler_mut(&mut self) -> &mut Handler {
        &mut self.handler
    }
}

impl<Handler> Drop for DeclarationWatch<Handler> {
    fn drop(&mut self) {
        if self.inner.undeclare_on_drop {
            if let Err(error) = self.undeclare_impl() {
                error!(error);
            }
        }
    }
}

impl<Handler: Send> UndeclarableSealed<()> for DeclarationWatch<Handler> {
    type Undeclaration = DeclarationWatchUndeclaration<Handler>;

    fn undeclare_inner(self, _: ()) -> Self::Undeclaration {
        DeclarationWatchUndeclaration {
            watch: self,
            wait_callbacks: false,
        }
    }
}

impl<Handler> std::ops::Deref for DeclarationWatch<Handler> {
    type Target = Handler;

    fn deref(&self) -> &Self::Target {
        &self.handler
    }
}

impl<Handler> std::ops::DerefMut for DeclarationWatch<Handler> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.handler
    }
}

/// A [`Resolvable`] returned by [`DeclarationWatch::undeclare`].
pub struct DeclarationWatchUndeclaration<Handler> {
    watch: DeclarationWatch<Handler>,
    wait_callbacks: bool,
}

impl<Handler> fmt::Debug for DeclarationWatchUndeclaration<Handler> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeclarationWatchUndeclaration")
            .field("watch", &self.watch)
            .field("wait_callbacks", &self.wait_callbacks)
            .finish()
    }
}

impl<Handler> DeclarationWatchUndeclaration<Handler> {
    /// Return only once every call of the watch's callback under way has returned.
    pub fn wait_callbacks(mut self) -> Self {
        self.wait_callbacks = true;
        self
    }
}

impl<Handler> Resolvable for DeclarationWatchUndeclaration<Handler> {
    type To = ZResult<()>;
}

impl<Handler> Wait for DeclarationWatchUndeclaration<Handler> {
    fn wait(mut self) -> <Self as Resolvable>::To {
        self.watch.undeclare_impl()?;
        if self.wait_callbacks {
            self.watch.callback_sync_group.wait();
        }
        Ok(())
    }
}

impl<Handler> IntoFuture for DeclarationWatchUndeclaration<Handler> {
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(self.wait())
    }
}

/// A builder of a [`DeclarationWatch`], returned by [`Session::declare_declaration_watch`]. The
/// watch is told first what the peers hold when it is declared, then what they declare and retract
/// after, on every link the session holds and every one that comes up later.
#[derive(Debug)]
pub struct DeclarationWatchBuilder<'a, 'b, Handler> {
    pub(crate) session: &'a Session,
    pub(crate) kind: DeclarationKind,
    pub(crate) key_expr: Option<ZResult<KeyExpr<'b>>>,
    pub(crate) handler: Handler,
}

impl<'b, Handler> DeclarationWatchBuilder<'_, 'b, Handler> {
    /// Tell the watch only of the declarations whose key intersects `key_expr`, and of their
    /// retractions; with none, of every key. A retraction whose declaration's key the engine does
    /// not record (a token's) is told under no key, so a watch narrowed to one is not told it.
    pub fn key_expr<TryIntoKeyExpr>(mut self, key_expr: TryIntoKeyExpr) -> Self
    where
        TryIntoKeyExpr: TryInto<KeyExpr<'b>>,
        <TryIntoKeyExpr as TryInto<KeyExpr<'b>>>::Error: Into<zenoh_result::Error>,
    {
        self.key_expr = Some(key_expr.try_into().map_err(Into::into));
        self
    }
}

impl<'a, 'b> DeclarationWatchBuilder<'a, 'b, DefaultHandler> {
    /// Receive the events with a callback.
    #[inline]
    pub fn callback<F>(
        self,
        callback: F,
    ) -> DeclarationWatchBuilder<'a, 'b, Callback<DeclarationEvent>>
    where
        F: Fn(DeclarationEvent) + Send + Sync + 'static,
    {
        self.with(Callback::from(callback))
    }

    /// Receive the events with a mutable callback.
    #[inline]
    pub fn callback_mut<F>(
        self,
        callback: F,
    ) -> DeclarationWatchBuilder<'a, 'b, Callback<DeclarationEvent>>
    where
        F: FnMut(DeclarationEvent) + Send + Sync + 'static,
    {
        self.callback(crate::api::handlers::locked(callback))
    }

    /// Receive the events with a [`Handler`](IntoHandler).
    #[inline]
    pub fn with<Handler>(self, handler: Handler) -> DeclarationWatchBuilder<'a, 'b, Handler>
    where
        Handler: IntoHandler<DeclarationEvent>,
    {
        DeclarationWatchBuilder {
            session: self.session,
            kind: self.kind,
            key_expr: self.key_expr,
            handler,
        }
    }
}

impl<Handler> Resolvable for DeclarationWatchBuilder<'_, '_, Handler>
where
    Handler: IntoHandler<DeclarationEvent> + Send,
    Handler::Handler: Send,
{
    type To = ZResult<DeclarationWatch<Handler::Handler>>;
}

impl<Handler> Wait for DeclarationWatchBuilder<'_, '_, Handler>
where
    Handler: IntoHandler<DeclarationEvent> + Send,
    Handler::Handler: Send,
{
    fn wait(self) -> <Self as Resolvable>::To {
        let key_expr = self.key_expr.transpose()?;
        let callback_sync_group = self.session.callback_group();
        let (callback, handler) = self.handler.into_handler();
        let session = self.session.downgrade();
        let row = session.declare_decl_watch_inner(
            self.kind,
            key_expr.as_ref(),
            callback,
            callback_sync_group.notifier(),
        )?;
        Ok(DeclarationWatch {
            inner: DeclarationWatchInner {
                session,
                row,
                undeclare_on_drop: true,
            },
            handler,
            callback_sync_group,
        })
    }
}

impl<Handler> IntoFuture for DeclarationWatchBuilder<'_, '_, Handler>
where
    Handler: IntoHandler<DeclarationEvent> + Send,
    Handler::Handler: Send,
{
    type Output = <Self as Resolvable>::To;
    type IntoFuture = Ready<<Self as Resolvable>::To>;

    fn into_future(self) -> Self::IntoFuture {
        std::future::ready(crate::api::cancellation::blocking(|| self.wait()))
    }
}
