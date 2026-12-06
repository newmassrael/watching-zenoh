// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Request dispatch: map a parsed HTTP request onto a [`Session`] operation.
//!
//! `GET`/`POST` -> [`Session::get`] (JSON reply array, or raw first
//! reply with `?_raw`); `PUT`/`PATCH` -> [`Session::put`];
//! `DELETE` -> [`Session::delete`]; `OPTIONS` -> a CORS preflight
//! answer. The URL path becomes the keyexpr via [`path_to_keyexpr`] (zenoh
//! `path_to_key_expr` parity: strip the leading `/`, resolve the `@/local`
//! admin alias, canonicalise — an invalid keyexpr is `400`).

use tokio::time::{timeout, Duration};

use zenoh::bytes::Encoding;
use zenoh::key_expr::KeyExpr;
use zenoh::query::{ConsolidationMode, Parameters, Reply, Selector};
use zenoh::time::Timestamp;
use zenoh::Session;

use wz_session_core::keyexpr_canon::canonize_keyexpr;
use wz_session_core::selector_params::has_param;

use crate::http::{Method, Request, Response};

/// The raw-response selector flag (zenoh REST plugin `RAW_KEY`,
/// zenoh-plugin-rest/src/lib.rs:62).
const RAW_KEY: &str = "_raw";
/// The time-range selector key (zenoh `ZenohParameters::TIME_RANGE_KEY`,
/// zenoh/src/api/selector.rs:145).
const TIME_KEY: &str = "_time";
use crate::{json, QUERY_TIMEOUT_MS};

/// One collected reply, copied out of the [`Reply`] the session handed over.
struct ReplyRow {
    /// The reply's key, or `None` for an error reply, which has none.
    key: Option<String>,
    payload: Vec<u8>,
    /// The encoding of the reply's arm: the error's for an error, the
    /// sample's otherwise. Kept whole, schema included: the schema-vs-no-schema
    /// split is what selects zenoh's `value` branch, and the rendered
    /// `encoding` carries the `;schema` suffix zenoh emits.
    encoding: Encoding,
    /// The reply's timestamp, if it carried one.
    timestamp: Option<Timestamp>,
}

impl ReplyRow {
    /// The row `reply` is kept as.
    fn of(reply: &Reply) -> Self {
        match reply.result() {
            Ok(sample) => Self {
                key: Some(sample.key_expr().as_str().to_string()),
                payload: sample.payload().to_bytes().into_owned(),
                encoding: sample.encoding().clone(),
                timestamp: sample.timestamp().copied(),
            },
            Err(error) => Self {
                key: None,
                payload: error.payload().to_bytes().into_owned(),
                encoding: error.encoding().clone(),
                timestamp: None,
            },
        }
    }

    /// The key a rendering shows: zenoh's REST plugin shows an error reply
    /// under `ERROR`.
    fn shown_key(&self) -> &str {
        self.key.as_deref().unwrap_or("ERROR")
    }
}

/// The result of dispatching a request: either a complete buffered response,
/// or (feature `rest-sse-subscribe`) a keyexpr to stream as Server-Sent Events.
pub enum Outcome {
    Response(Response),
    /// A `GET` with `Accept: text/event-stream` — the caller streams
    /// `declare_subscriber(keyexpr)` samples as SSE events over the connection.
    #[cfg(feature = "rest-sse-subscribe")]
    Sse(String),
}

/// Does this request ask for an SSE stream (`Accept: text/event-stream`)?
fn is_event_stream(req: &Request) -> bool {
    req.headers
        .get("accept")
        .is_some_and(|a| a.contains("text/event-stream"))
}

/// R311y501 — does this request ask for the HTML rendering?
///
/// Upstream reads the FIRST media type of `Accept` and compares it for equality
/// with `text/html` (`plugin-rest/src/lib.rs:362-376`: split on `;`, then on
/// `,`, take `[0]`), so `Accept: text/html, application/json` is HTML while
/// `application/json, text/html` is JSON. A `contains` test — which is what
/// [`is_event_stream`] can afford, `text/event-stream` never being a secondary
/// preference in practice — would get that backwards.
/// Takes the header VALUE rather than the `Request` so the preference-order
/// rule is directly unit-testable (`Headers` has no cross-module constructor,
/// and a test-only one would be a worse trade than this signature).
fn wants_html(accept: Option<&str>) -> bool {
    accept.is_some_and(|a| {
        a.split(';')
            .next()
            .unwrap_or_default()
            .split(',')
            .next()
            .unwrap_or_default()
            .trim()
            == "text/html"
    })
}

/// Escape a value for HTML text content.
///
/// A DELIBERATE, DOCUMENTED divergence from the reference, which interpolates
/// the keyexpr and the payload into its `<dt>`/`<dd>` RAW
/// (`plugin-rest/src/lib.rs:185-191`). Reproducing that would make any client
/// that can publish a sample able to inject script into any browser that later
/// GETs the key as HTML — a stored-XSS vector, in a surface whose whole purpose
/// is to be opened in a browser. wz is a superset of the reference, not a mirror
/// of its defects, so the escaping stays and the divergence is named here rather
/// than discovered later. The escaped set is the standard five.
fn html_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// Dispatch one parsed request to a session op and build the outcome.
pub async fn dispatch(session: &Session, req: Request) -> Outcome {
    let zid = session.zid().to_string();
    match req.method {
        Method::Options => Outcome::Response(Response::options()),
        Method::Get | Method::Post if is_event_stream(&req) => sse_outcome(&zid, &req),
        Method::Get | Method::Post => Outcome::Response(handle_query(session, &zid, &req).await),
        Method::Put | Method::Patch => {
            Outcome::Response(handle_write(session, &zid, &req, false).await)
        }
        Method::Delete => Outcome::Response(handle_write(session, &zid, &req, true).await),
        Method::Head => Outcome::Response(Response::empty(405, "Method Not Allowed")),
    }
}

/// SSE dispatch (feature-on): resolve the keyexpr and hand it to the streamer.
#[cfg(feature = "rest-sse-subscribe")]
fn sse_outcome(zid: &str, req: &Request) -> Outcome {
    match path_to_keyexpr(split_target(&req.target).0, zid) {
        Ok(ke) => Outcome::Sse(ke),
        Err(()) => Outcome::Response(Response::text(400, "Bad Request", "invalid keyexpr")),
    }
}

/// SSE dispatch (feature-off): report `501` rather than silently mis-answering
/// the `Accept: text/event-stream` request as a one-shot JSON query.
#[cfg(not(feature = "rest-sse-subscribe"))]
fn sse_outcome(_zid: &str, _req: &Request) -> Outcome {
    Outcome::Response(Response::text(
        501,
        "Not Implemented",
        "SSE (text/event-stream) not enabled in this build",
    ))
}

async fn handle_query(session: &Session, zid: &str, req: &Request) -> Response {
    let (path, query) = split_target(&req.target);
    let ke = match path_to_keyexpr(path, zid) {
        Ok(k) => k,
        Err(()) => return Response::text(400, "Bad Request", "invalid keyexpr"),
    };
    // R311y442 review (REVIEWER 1, finding 1) — the selector parameter list is
    // `;`-separated, not `&`-separated. Upstream's REST plugin reads it as
    // `Parameters::from(url.query())` then `contains_key(RAW_KEY)`
    // (zenoh-plugin-rest/src/lib.rs:435-442), i.e. the same dialect every other
    // zenoh selector uses; `;` is a legal RFC 3986 query sub-delim, so a
    // conformant `?_raw;_time=[now(-10s)..]` arrives here intact. The query
    // string goes out VERBATIM as the selector's parameters, so wz's local
    // reading and the downstream queryable's reading are of the same bytes.
    let raw = has_param(query, RAW_KEY);

    // Consolidation mirrors zenoh's REST plugin: a time-range selector
    // (`_time=...`) disables consolidation (each historical sample is kept),
    // otherwise Latest.
    // Presence, not a prefix match: upstream asks `parameters.time_range().is_some()`
    // (lib.rs:437), and a valueless `_time` is a key with an empty value rather
    // than an absent key.
    let consolidation = if has_param(query, TIME_KEY) {
        ConsolidationMode::None
    } else {
        ConsolidationMode::Latest
    };
    let key_expr = match KeyExpr::try_from(ke) {
        Ok(key_expr) => key_expr,
        Err(_) => return Response::text(400, "Bad Request", "invalid keyexpr"),
    };
    let selector = Selector::owned(key_expr, Parameters::from(query.to_string()));
    let mut get = session
        .get(selector)
        .consolidation(consolidation)
        .timeout(Duration::from_millis(u64::from(QUERY_TIMEOUT_MS)));
    // R311y501 — forward the request BODY as the query's VALUE, with its
    // Content-Type as the encoding, as upstream does
    // (`plugin-rest/src/lib.rs:448-453`: a non-empty body becomes
    // `.payload(body).encoding(content_type)`). An ABSENT Content-Type leaves
    // the encoding at its default (`zenoh/bytes`).
    if !req.body.is_empty() {
        get = get.payload(req.body.clone());
        if let Some(ct) = req.headers.get("content-type") {
            get = get.encoding(Encoding::from(ct));
        }
    }
    let replies = match get.await {
        Ok(replies) => replies,
        Err(e) => return Response::text(500, "Internal Server Error", &e.to_string()),
    };

    // The replies end when the query does: at its last answer, or at its
    // timeout. The HTTP-side bound is a little longer, so the query's own end
    // wins the race and this one only guards a session that never ends it.
    let mut rows = Vec::new();
    let _ = timeout(
        Duration::from_millis(u64::from(QUERY_TIMEOUT_MS) + 500),
        async {
            while let Ok(reply) = replies.recv_async().await {
                rows.push(ReplyRow::of(&reply));
            }
        },
    )
    .await;

    if raw {
        match rows.first() {
            // R311y501 — the Content-Type is the sample's encoding, exactly as
            // upstream's `to_raw_response` takes it (an absent hint is already
            // `zenoh/bytes` via `mime_or_default`, so the former
            // `application/octet-stream` empty-string fallback is unreachable
            // and gone rather than left as dead cover).
            Some(r) => Response::raw(r.encoding.to_string(), r.payload.clone()),
            None => Response::empty(200, "OK"),
        }
    } else if wants_html(req.headers.get("accept")) {
        // R311y501 — the `Accept: text/html` rendering, a named residual
        // ("wz having zero text/html handling, where upstream renders a
        // definition list"). Upstream's shape, `to_html` / `sample_to_html`
        // (`plugin-rest/src/lib.rs:185-217`): one `<dt>key</dt>\n<dd>value</dd>`
        // per reply, joined by a newline, wrapped in `<dl>`.
        let mut items = Vec::with_capacity(rows.len());
        for r in rows.iter() {
            let key = r.shown_key();
            items.push(format!(
                "<dt>{}</dt>\n<dd>{}</dd>\n",
                html_escape(key),
                html_escape(&String::from_utf8_lossy(&r.payload))
            ));
        }
        Response::raw(
            "text/html".to_string(),
            format!("<dl>\n{}\n</dl>\n", items.join("\n")).into_bytes(),
        )
    } else {
        let mut items = Vec::with_capacity(rows.len());
        for r in rows.iter() {
            let key = r.shown_key();
            let value = json::payload_to_json(&r.payload, &r.encoding);
            let timestamp = json::timestamp_json(r.timestamp.as_ref());
            items.push(json::sample_object(
                key,
                &value,
                &r.encoding.to_string(),
                &timestamp,
            ));
        }
        Response::json(format!("[{}]", items.join(",")).into_bytes())
    }
}

async fn handle_write(session: &Session, zid: &str, req: &Request, is_delete: bool) -> Response {
    let (path, _query) = split_target(&req.target);
    let ke = match path_to_keyexpr(path, zid) {
        Ok(k) => k,
        Err(()) => return Response::text(400, "Bad Request", "invalid keyexpr"),
    };

    let result = if is_delete {
        session.delete(ke).await
    } else {
        // Content-Type -> encoding; an absent header uses the default encoding
        // (zenoh's `unwrap_or_default()`), NOT a forced octet-stream.
        let put = session.put(ke, req.body.clone());
        match req.headers.get("content-type") {
            Some(ct) => put.encoding(Encoding::from(ct)).await,
            None => put.await,
        }
    };

    match result {
        Ok(_) => Response::empty(200, "OK"),
        // R2423 (open-debt item 688) — the BODY carries the error, which is
        // upstream's shape at the 1.10.0 pin:
        // `plugins/zenoh-plugin-rest/src/lib.rs`
        // @ `Err(err) => (StatusCode::INTERNAL_SERVER_ERROR`. This used to
        // answer the constant `"publish failed"` and DISCARD the typed error,
        // which is why
        // a consumer holding only the HTTP response could not tell a dead
        // session (`TransportUnavailable`) from an oversized payload
        // (`ExceedsCapacity`) and had to report the 500 as unattributed. The
        // status stays 500 for parity even though the transport case is
        // arguably a 503: diverging on the code would break a client that reads
        // it, while the body upstream already fills was simply empty here.
        Err(e) => Response::text(500, "Internal Server Error", &e.to_string()),
    }
}

/// Split a request-target into `(path, query)` at the first `?`.
fn split_target(target: &str) -> (&str, &str) {
    match target.split_once('?') {
        Some((path, query)) => (path, query),
        None => (target, ""),
    }
}

/// Map a URL path to a canonical keyexpr (zenoh `path_to_key_expr` parity).
/// Strips the leading `/`, resolves the `@/local` admin alias to `@/<zid>`,
/// then canonicalises; an invalid keyexpr yields `Err(())` (-> `400`). `zid`
/// is the session's id as it displays, the form the admin space registers its
/// `@/<zid>/<whatami>` root under.
fn path_to_keyexpr(path: &str, zid: &str) -> Result<String, ()> {
    let p = path.strip_prefix('/').unwrap_or(path);
    let raw = if p == "@/local" {
        format!("@/{zid}")
    } else if let Some(suffix) = p.strip_prefix("@/local/") {
        format!("@/{zid}/{suffix}")
    } else {
        p.to_string()
    };
    match canonize_keyexpr(&raw) {
        Ok(canon) => Ok(canon.as_str().to_string()),
        Err(_) => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An error reply is shown under `ERROR`, as zenoh's REST plugin shows it;
    /// any other under its key. Turned red by a row that shows an error's
    /// absent key as the empty string.
    #[test]
    fn an_error_reply_is_shown_under_error() {
        let row = |key: Option<&str>| ReplyRow {
            key: key.map(str::to_string),
            payload: Vec::new(),
            encoding: Encoding::default(),
            timestamp: None,
        };
        assert_eq!(row(Some("demo/r")).shown_key(), "demo/r");
        assert_eq!(row(None).shown_key(), "ERROR");
    }

    /// Upstream reads the FIRST media type of `Accept`, so preference ORDER
    /// decides — a `contains` test would call the second row HTML too.
    #[test]
    fn wants_html_reads_the_first_accepted_media_type() {
        assert!(wants_html(Some("text/html")));
        assert!(wants_html(Some("text/html, application/json")));
        assert!(wants_html(Some("text/html;charset=utf-8")));
        assert!(wants_html(Some(" text/html ")));
        // Order decides: HTML as a SECOND preference is not the chosen type.
        assert!(!wants_html(Some("application/json, text/html")));
        assert!(!wants_html(Some("application/json")));
        assert!(!wants_html(None));
    }

    /// wz ESCAPES where the reference interpolates raw — the documented,
    /// deliberate divergence. A payload that would inject script must not.
    #[test]
    fn html_escape_neutralises_injection() {
        assert_eq!(
            html_escape("<script>alert('x')</script>"),
            "&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt;"
        );
        assert_eq!(html_escape("a & b \"q\""), "a &amp; b &quot;q&quot;");
        assert_eq!(html_escape("plain"), "plain");
    }

    #[test]
    fn split_target_splits_on_question() {
        assert_eq!(split_target("/a/b"), ("/a/b", ""));
        assert_eq!(split_target("/a/b?_raw"), ("/a/b", "_raw"));
        assert_eq!(split_target("/a?x=1&y=2"), ("/a", "x=1&y=2"));
    }

    #[test]
    fn path_to_keyexpr_strips_and_canonicalises() {
        assert_eq!(path_to_keyexpr("/demo/key", "ab").unwrap(), "demo/key");
        // Collapsing leading slash + a trailing slash is a non-canonical form
        // canonize_keyexpr rejects (empty chunk).
        assert!(path_to_keyexpr("/demo//key", "ab").is_err());
    }

    /// `@/local` resolves to the session's id as it displays: LE bytes read as
    /// a u128 and shown in hex, the form the admin space registers its root
    /// under, NOT a per-byte "0102ab". Turned red by a bridge that renders the
    /// id's bytes itself.
    #[test]
    fn path_to_keyexpr_resolves_local_alias() {
        let zid = zenoh::session::ZenohId::try_from(&[0x01u8, 0x02, 0xab][..])
            .expect("a zid of three bytes")
            .to_string();
        assert_eq!(zid, "ab0201");
        assert_eq!(path_to_keyexpr("/@/local", &zid).unwrap(), "@/ab0201");
        assert_eq!(
            path_to_keyexpr("/@/local/status", &zid).unwrap(),
            "@/ab0201/status"
        );
    }
}
