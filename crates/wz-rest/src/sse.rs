// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Server-Sent Events streaming (feature `rest-sse-subscribe`) — the SSE half
//! of the REST bridge, the compile-time-composed mirror of zenoh's REST plugin
//! `text/event-stream` path (`plugins/zenoh-plugin-rest/src/lib.rs:373`).
//!
//! A `GET` with `Accept: text/event-stream` becomes a `declare_subscriber` on
//! the request keyexpr; each received sample is streamed to the HTTP client as
//! an SSE event (`event: <PUT|DELETE>\ndata: <json-sample>\n\n`) until the
//! client disconnects, at which point the subscriber drops and undeclares. The
//! subscriber hands each sample to this task through a bounded FIFO
//! ([`CHANNEL_CAP`]); a periodic SSE comment (`:\n\n`) keeps an idle stream
//! alive AND detects a vanished client (the write errors) so the subscriber is
//! torn down promptly.

use std::io;

use tokio::io::AsyncWriteExt;
use tokio::time::{interval, timeout, Duration};

use zenoh::bytes::Encoding;
use zenoh::handlers::FifoChannel;
use zenoh::sample::{Sample, SampleKind};
use zenoh::time::Timestamp;
use zenoh::Session;

use crate::http::Response;
use crate::{json, WRITE_TIMEOUT};

/// Idle keepalive cadence — an SSE comment written on this interval both keeps
/// intermediaries from closing an idle stream and probes for a vanished client.
const KEEPALIVE: Duration = Duration::from_secs(15);

/// Bound on the queue between the subscriber and this socket-writing task. It
/// caps the server memory a slow reader can pin. A full queue makes the
/// subscriber WAIT rather than drop the newest sample, which is what upstream's
/// REST plugin gets from its FIFO handler: a slow SSE client slows its source
/// instead of silently losing events.
const CHANNEL_CAP: usize = 1024;

/// The SSE response head: `200`, `text/event-stream`, no `Content-Length` (the
/// body is open-ended, delimited by connection close), CORS.
pub(crate) const SSE_HEADERS: &[u8] = b"HTTP/1.1 200 OK\r\n\
Content-Type: text/event-stream\r\n\
Cache-Control: no-cache\r\n\
Access-Control-Allow-Origin: *\r\n\
Connection: close\r\n\r\n";

/// One received sample, as an event is made of it.
struct SseSample {
    kind: SampleKind,
    key: String,
    payload: Vec<u8>,
    /// The sample's encoding, whole: the schema-vs-no-schema split is what
    /// selects zenoh's `value` rendering branch.
    encoding: Encoding,
    /// The sample's timestamp, if it carried one.
    timestamp: Option<Timestamp>,
}

impl SseSample {
    /// What an event is made of, taken from `sample`.
    fn of(sample: &Sample) -> Self {
        Self {
            kind: sample.kind(),
            key: sample.key_expr().as_str().to_string(),
            payload: sample.payload().to_bytes().into_owned(),
            encoding: sample.encoding().clone(),
            timestamp: sample.timestamp().copied(),
        }
    }
}

/// Stream `declare_subscriber(keyexpr)` samples to `wr` as SSE events until the
/// client disconnects. The subscriber is undeclared when this returns.
pub async fn stream<W: AsyncWriteExt + Unpin>(session: &Session, keyexpr: String, wr: &mut W) {
    let subscriber = match session
        .declare_subscriber(keyexpr)
        .with(FifoChannel::new(CHANNEL_CAP))
        .await
    {
        Ok(subscriber) => subscriber,
        // R2423 (open-debt item 688) — same as the write path: the typed error
        // travels in the BODY instead of being flattened to a constant.
        Err(e) => {
            let bytes = Response::text(500, "Internal Server Error", &e.to_string()).encode();
            let _ = wr.write_all(&bytes).await;
            return;
        }
    };

    // Open the event stream; if the client is already gone, drop (undeclare).
    if write_all_timed(wr, SSE_HEADERS).await.is_err() {
        return;
    }

    let mut keepalive = interval(KEEPALIVE);
    keepalive.tick().await; // consume the immediate first tick

    loop {
        tokio::select! {
            received = subscriber.recv_async() => match received {
                Ok(sample) => {
                    let event = format_event(&SseSample::of(&sample));
                    if write_all_timed(wr, event.as_bytes()).await.is_err() {
                        break;
                    }
                }
                // The session closed under the subscriber: the stream ends.
                Err(_) => break,
            },
            _ = keepalive.tick() => {
                // SSE comment keepalive — doubles as the disconnect probe.
                if write_all_timed(wr, b":\n\n").await.is_err() {
                    break;
                }
            }
        }
    }
    // `subscriber` drops here -> UndeclareSubscriber on the wire.
}

/// Format one sample as an SSE event: `event: <PUT|DELETE>\ndata: <json>\n\n`
/// (the `data` is one `JSONSample` object, mirroring zenoh's per-sample SSE
/// payload). The compact JSON is single-line, so one `data:` line suffices.
fn format_event(sample: &SseSample) -> String {
    let name = match sample.kind {
        SampleKind::Put => "PUT",
        SampleKind::Delete => "DELETE",
    };
    let value = json::payload_to_json(&sample.payload, &sample.encoding);
    let timestamp = json::timestamp_json(sample.timestamp.as_ref());
    let object = json::sample_object(
        &sample.key,
        &value,
        &sample.encoding.to_string(),
        &timestamp,
    );
    format!("event: {name}\ndata: {object}\n\n")
}

/// Write all bytes under [`WRITE_TIMEOUT`] + flush; a timeout or socket error
/// (client gone) is surfaced as `Err` so the stream loop tears the subscriber
/// down.
async fn write_all_timed<W: AsyncWriteExt + Unpin>(wr: &mut W, bytes: &[u8]) -> io::Result<()> {
    match timeout(WRITE_TIMEOUT, async {
        wr.write_all(bytes).await?;
        wr.flush().await
    })
    .await
    {
        Ok(result) => result,
        Err(_) => Err(io::Error::new(io::ErrorKind::TimedOut, "sse write timeout")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zenoh::time::{TimestampId, NTP64};

    #[test]
    fn format_event_shape() {
        let sample = SseSample {
            kind: SampleKind::Put,
            key: "demo/k".to_string(),
            payload: b"v".to_vec(),
            encoding: Encoding::TEXT_PLAIN,
            timestamp: None,
        };
        assert_eq!(
            format_event(&sample),
            "event: PUT\ndata: {\"key\":\"demo/k\",\"value\":\"v\",\"encoding\":\"text/plain\",\"timestamp\":null}\n\n"
        );
    }

    /// An unencoded sample renders zenoh's default, NOT the empty string —
    /// measured against a real zenohd DELETE event.
    #[test]
    fn format_event_delete_empty_payload_is_null() {
        let sample = SseSample {
            kind: SampleKind::Delete,
            key: "demo/k".to_string(),
            payload: Vec::new(),
            encoding: Encoding::default(),
            timestamp: None,
        };
        assert_eq!(
            format_event(&sample),
            "event: DELETE\ndata: {\"key\":\"demo/k\",\"value\":null,\"encoding\":\"zenoh/bytes\",\"timestamp\":null}\n\n"
        );
    }

    /// A stamped JSON sample renders BOTH the embedded value and the zenoh
    /// `<ntp64>/<zid-hex>` timestamp — and the event stays ONE `data:` line
    /// even though the source payload was pretty-printed across newlines.
    #[test]
    fn format_event_embeds_json_and_stamps() {
        let sample = SseSample {
            kind: SampleKind::Put,
            key: "demo/k".to_string(),
            payload: b"{\n  \"a\": 1\n}".to_vec(),
            encoding: Encoding::APPLICATION_JSON,
            timestamp: Some(Timestamp::new(
                NTP64(42),
                TimestampId::try_from(&[0x1a, 0x2b, 0x3c][..]).expect("an id of three bytes"),
            )),
        };
        let event = format_event(&sample);
        assert_eq!(
            event,
            "event: PUT\ndata: {\"key\":\"demo/k\",\"value\":{\"a\":1},\"encoding\":\"application/json\",\"timestamp\":\"42/3c2b1a\"}\n\n"
        );
        // Exactly two newlines beyond the event/data split: the SSE terminator.
        assert_eq!(event.matches('\n').count(), 3);
    }
}
