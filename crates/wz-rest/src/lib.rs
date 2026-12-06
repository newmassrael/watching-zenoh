// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! # wz-rest — the §5.26 REST -> zenoh bridge (`rest-http-bridge`)
//!
//! A light, HAND-ROLLED HTTP/1.1 server (ZERO external HTTP dependency) that
//! bridges HTTP clients to a session of wz's Rust API ([`Session`]), as
//! upstream's plugin bridges them to a session of upstream's:
//!
//! | HTTP                         | Session op                            |
//! |------------------------------|---------------------------------------|
//! | `GET`/`POST` `/key/expr`     | [`get`] -> JSON reply array           |
//! | `GET .. ?_raw`               | [`get`] -> first reply, raw bytes     |
//! | `PUT`/`PATCH` `/key` + body  | [`put`] (Content-Type -> encoding)    |
//! | `DELETE` `/key`              | [`delete`]                            |
//!
//! It is the compile-time-composed superset of zenoh's `zenoh-plugin-rest`
//! (which is a dlopen `.so` plugin over `tide`): no plugin host-trait, ABI
//! gate, or lifecycle FSM — the whole bridge is gated behind the
//! `rest-http-bridge` cargo feature and, being std/AP-only, lives in its own
//! crate so no_std/MCU builds never pull it.
//!
//! ## It reports itself on the adminspace
//!
//! Upstream's plugin is introspectable through the node it runs in: the
//! adminspace hands it its own status key and replies whatever it returns
//! (`RunningPluginTrait::adminspace_getter`). wz keeps that, with the
//! subsystem still owning its rendering — see [`admin`]. A host passes a
//! [`RestAdmin`] to [`serve_with_admin`] / [`serve_on_with_admin`] and folds
//! [`RestAdmin::plugin_record`] into the slice its admin queryable rebuilds per
//! GET, and the node then answers `@/<zid>/<whatami>/plugins/rest` and
//! `.../status/plugins/rest/{version,port}` as a zenohd with the plugin loaded
//! does. A host whose registry reports compiled-in subsystems (the tokio
//! engine's `compiled_plugins`, under the `wz` facade's `rest-http-bridge`)
//! reports the bridge as `Loaded` when it does nothing more.
//!
//! ## SECURITY — read before deploying
//!
//! **A loopback bind is a network-exposure boundary, NOT authentication.**
//! [`serve`] performs NO authentication and NO access control; it exposes the
//! whole keyspace to whoever can reach the socket. Even bound to `127.0.0.1`:
//!
//! - **Any local process** (on a shared / multi-user host, that includes other
//!   users — loopback is not per-user isolated) can read, put, and delete the
//!   entire keyspace without credentials.
//! - Responses carry `Access-Control-Allow-Origin: *` and the `Host` header is
//!   not validated, so **any web page the user visits** can issue `GET`/`POST`
//!   (query) requests to `127.0.0.1:<port>` cross-origin and read the JSON
//!   response body — keyspace exfiltration with no DNS-rebinding needed.
//! - The SSE stream (feature `rest-sse-subscribe`) amplifies that into a
//!   PERSISTENT live tap: an `EventSource` from any origin keeps receiving the
//!   keyspace in real time for as long as the tab stays open, not just a
//!   one-shot snapshot. [`serve`] also imposes no cap on concurrent
//!   connections/subscribers, so long-lived streams accumulate server
//!   resources.
//!
//! Run this only as a local development / debugging convenience, on a trusted
//! single-user host, where the keyspace is not treated as confidential. For a
//! network-exposed or access-controlled deployment, front it with a reverse
//! proxy that adds TLS + authentication, or do not use it.
//!
//! ## Deployment
//!
//! [`serve`] drives its operations on a clone of the caller's [`Session`], on
//! the tokio runtime it is awaited on. A `GET` is bounded by
//! [`QUERY_TIMEOUT_MS`], the session's own query timeout, so a queryable that
//! never answers ends the request rather than holding it.
//!
//! [`get`]: zenoh::Session::get
//! [`put`]: zenoh::Session::put
//! [`delete`]: zenoh::Session::delete

use std::io;
use std::net::SocketAddr;

use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{timeout, Duration};

use zenoh::Session;

pub mod admin;
mod bridge;
mod http;
mod json;
#[cfg(feature = "rest-sse-subscribe")]
mod sse;

pub use admin::RestAdmin;

/// Default GET query timeout (ms). A `GET` whose queryable never answers is
/// bounded to this so the HTTP connection cannot hang forever; the HTTP-side
/// wait is a little longer so the query's own end wins the race.
pub const QUERY_TIMEOUT_MS: u32 = 10_000;

/// Per-connection read timeout. A client that opens a connection and stalls
/// (never completing the request head or body) is dropped after this, so a
/// slow/broken/hostile local client cannot pin a task + fd forever.
const READ_TIMEOUT: Duration = Duration::from_secs(15);

/// Write timeout for the response (best-effort; a wedged client must not pin
/// the handler task on the write side either).
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);

/// Serve the REST bridge on `addr`, bridging every accepted HTTP connection to
/// `session`. Runs until the listener errors (e.g. cancelled by dropping the
/// future). The `@/local` admin alias resolves to the session's own id
/// (zenoh `path_to_key_expr` parity).
///
/// SECURITY: see the crate-level docs. Prefer a `127.0.0.1` `addr`; binding a
/// routable interface exposes an unauthenticated keyspace gateway.
pub async fn serve(session: Session, addr: SocketAddr) -> io::Result<()> {
    serve_with_admin(session, addr, RestAdmin::new()).await
}

/// Like [`serve`], but reports the bridge's live serving state through `admin`
/// so a host can put it on the adminspace as the `rest` plugin
/// ([`RestAdmin::plugin_record`]). `addr` may carry port 0 — the record then
/// reports the address the OS actually assigned.
pub async fn serve_with_admin(
    session: Session,
    addr: SocketAddr,
    admin: RestAdmin,
) -> io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    serve_on_with_admin(listener, session, admin).await
}

/// Like [`serve`], but drives an already-bound listener. Useful when the caller
/// needs the concrete bound address first (e.g. a test binding `127.0.0.1:0`
/// and reading [`TcpListener::local_addr`] before serving).
pub async fn serve_on(listener: TcpListener, session: Session) -> io::Result<()> {
    serve_on_with_admin(listener, session, RestAdmin::new()).await
}

/// Like [`serve_on`], but reports the bridge's live serving state through
/// `admin` so a host can put it on the adminspace as the `rest` plugin
/// ([`RestAdmin::plugin_record`]).
///
/// The handle is filled with the listener's own `local_addr` before the first
/// accept and cleared when this function returns, so what the adminspace
/// reports is read off the accept loop rather than off a flag the host keeps in
/// step by hand.
pub async fn serve_on_with_admin(
    listener: TcpListener,
    session: Session,
    admin: RestAdmin,
) -> io::Result<()> {
    // Bound BEFORE the first accept and released on every exit path (including
    // the listener error below) — see `admin::ServingGuard`.
    let _serving = admin.serving(listener.local_addr()?);

    loop {
        let (stream, _peer) = listener.accept().await?;
        let session = session.clone();
        // One task per connection, on the runtime the accept loop runs on: a
        // slow client holds its own task and no other.
        tokio::spawn(async move {
            handle_connection(session, stream).await;
        });
    }
}

/// Handle one accepted connection: read+parse one request under a timeout,
/// dispatch it, write one response, close (no keep-alive — `Connection: close`).
async fn handle_connection(session: Session, mut stream: TcpStream) {
    let (mut rd, mut wr) = stream.split();

    let outcome = match timeout(READ_TIMEOUT, http::read_request(&mut rd)).await {
        // Timed out waiting for a complete request head/body.
        Err(_) => bridge::Outcome::Response(http::Response::text(
            408,
            "Request Timeout",
            "request read timed out",
        )),
        // Clean connection close before any request — nothing to answer.
        Ok(Err(http::ParseError::Empty)) => return,
        // Malformed request -> the mapped HTTP status.
        Ok(Err(http::ParseError::Status(code, reason))) => {
            bridge::Outcome::Response(http::Response::text(code, reason, reason))
        }
        // A well-formed request -> dispatch to the bridge.
        Ok(Ok(request)) => bridge::dispatch(&session, request).await,
    };

    match outcome {
        bridge::Outcome::Response(response) => {
            let bytes = response.encode();
            let _ = timeout(WRITE_TIMEOUT, async {
                let _ = wr.write_all(&bytes).await;
                let _ = wr.flush().await;
            })
            .await;
        }
        // An SSE stream takes over the connection: declare the subscriber and
        // stream its samples until the client disconnects (then undeclare).
        #[cfg(feature = "rest-sse-subscribe")]
        bridge::Outcome::Sse(keyexpr) => {
            sse::stream(&session, keyexpr, &mut wr).await;
        }
    }
}
