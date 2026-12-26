// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The upper tester of the zenoh conformance test suite above zenoh's Rust API: a program of that
//! API, with the protocol's rules from `wz-conformance-ut`.
//!
//!   ut-zenoh <tmp-listen-address> <implementation> [<statement-digest>]
//!
//! It listens for the lower tester's connection on <tmp-listen-address> (host:port, an interface
//! other than the test link's, or "-" for the listening socket that is its standard input) and
//! serves it until the lower tester closes it. Which implementation it is above is the `zenoh` its
//! package depends on.
//!
//! An undeclaration of this API takes its entity whatever it answers, so one that fails leaves no
//! entity: it answers failed, and its handle is gone.

use std::fmt::Display;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use sce_forge_runtime::portable::{Heap, SceBytes, SceString};
use wz_conformance_ut::executor::{
    text, timestamp_id, Adapter, Bytes, Failure, Identity, Kept, Observation,
};
use wz_conformance_ut::tmp::tmp_ind_reply::TmpIndReplyPayload;
use wz_conformance_ut::tmp::tmp_ind_sample::TmpIndSamplePayload;
use wz_conformance_ut::tmp::tmp_ind_sample_sample_kind::TmpIndSampleSampleKind;
use wz_conformance_ut::tmp::tmp_req_get::TmpReqGetPayload;
use wz_conformance_ut::tmp::tmp_req_get_consolidation::TmpReqGetConsolidation;
use wz_conformance_ut::tmp::tmp_req_get_target::TmpReqGetTarget;
use wz_conformance_ut::tmp::tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_declare::TmpReqPublisherDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_declare_congestion::TmpReqPublisherDeclareCongestion;
use wz_conformance_ut::tmp::tmp_req_publisher_declare_reliability::TmpReqPublisherDeclareReliability;
use wz_conformance_ut::tmp::tmp_req_publisher_delete::TmpReqPublisherDeletePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_put::TmpReqPublisherPutPayload;
use wz_conformance_ut::tmp::tmp_req_query_reply::TmpReqQueryReplyPayload;
use wz_conformance_ut::tmp::tmp_req_query_reply_sample_kind::TmpReqQueryReplySampleKind;
use wz_conformance_ut::tmp::tmp_req_queryable_declare::TmpReqQueryableDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_session_delete::TmpReqSessionDeletePayload;
use wz_conformance_ut::tmp::tmp_req_session_open::TmpReqSessionOpenPayload;
use wz_conformance_ut::tmp::tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode;
use wz_conformance_ut::tmp::tmp_req_session_put::TmpReqSessionPutPayload;
use wz_conformance_ut::tmp::tmp_req_session_put_congestion::TmpReqSessionPutCongestion;
use wz_conformance_ut::tmp::tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_subscriber_declare_locality::TmpReqSubscriberDeclareLocality;
use wz_conformance_ut::tmp::tmp_req_token_declare::TmpReqTokenDeclarePayload;
use wz_conformance_ut::tmp::tmp_result::TmpResult;
use wz_conformance_ut_c::observer::Observer;
use wz_conformance_ut_c::serve::listen_and_serve;
use zenoh::bytes::Encoding;
use zenoh::handlers::CallbackDrop;
use zenoh::key_expr::KeyExpr;
use zenoh::liveliness::LivelinessToken;
use zenoh::pubsub::{Publisher, Subscriber};
use zenoh::qos::{CongestionControl, Priority, Reliability};
use zenoh::query::{ConsolidationMode, Query, QueryTarget, Queryable, Reply};
use zenoh::sample::{Locality, Sample, SampleKind};
use zenoh::time::{Timestamp, TimestampId, NTP64};
use zenoh::{Config, Session, Wait};
use zenoh_ext::{AdvancedPublisher, AdvancedPublisherBuilderExt};

/// The observations queued at once before the lower tester is told how many were lost.
const QUEUE_CAPACITY: usize = 4096;

/// One entity the API made.
enum Entity {
    Session(Session),
    /// A key expression, and the session it was declared on, which undeclares it.
    Keyexpr(Session, KeyExpr<'static>),
    Publisher(Publisher<'static>),
    Advanced(Box<AdvancedPublisher<'static>>),
    Subscriber(Subscriber<()>),
    Queryable(Queryable<()>),
    Query(Query),
    /// A get ends by itself: the API hands back nothing for it.
    Get,
    Token(LivelinessToken),
}

/// Why `entity` is of another kind than its handle was checked to be.
const KIND: &str = "the executor hands an entity of the request's kind";

fn session_of(entity: &Entity) -> &Session {
    match entity {
        Entity::Session(session) => session,
        _ => unreachable!("{KIND}"),
    }
}

/// The timestamp a request states. Its two fields are there together or neither is: the executor asks
/// for no half of one.
fn timestamp_of(time: Option<u64>, id: &Option<Bytes>) -> Result<Option<Timestamp>, Failure> {
    let (Some(time), Some(id)) = (time, id) else {
        return Ok(None);
    };
    let id = TimestampId::try_from(id.as_slice()).map_err(|why| invalid("timestamp-id", why))?;
    Ok(Some(Timestamp::new(NTP64(time), id)))
}

/// Sends `$publication`, a put or a delete of either of the API's publishers, which spell their
/// options alike and have no trait of it, with the attachment and the timestamp of `$request`.
macro_rules! publish {
    ($publication:expr, $request:expr) => {{
        let mut publication = $publication;
        if let Some(attachment) = &$request.attachment {
            publication = publication.attachment(payload_of(attachment));
        }
        let timestamp = timestamp_of($request.timestamp_time, &$request.timestamp_id)?;
        if let Some(timestamp) = timestamp {
            publication = publication.timestamp(timestamp);
        }
        publication.wait().map_err(failed)
    }};
}

fn failed(why: impl Display) -> Failure {
    Failure::with_detail(TmpResult::Failed, &why.to_string())
}

fn invalid(field: &str, why: impl Display) -> Failure {
    Failure::with_detail(TmpResult::InvalidArgument, &format!("{field}: {why}"))
}

fn unsupported(why: &str) -> Failure {
    Failure::with_detail(TmpResult::Unsupported, why)
}

/// Why an ending that took its entity all the same failed.
fn over(why: zenoh::Error) -> Kept<Entity> {
    (None, failed(why))
}

fn key_of(keyexpr: &SceString<1024, Heap>) -> Result<KeyExpr<'static>, Failure> {
    KeyExpr::try_from(keyexpr.as_str().to_owned()).map_err(|why| invalid("keyexpr", why))
}

fn priority_of(priority: Option<u64>) -> Result<Option<Priority>, Failure> {
    let Some(priority) = priority else {
        return Ok(None);
    };
    // The API's own refusal names the file it was compiled from, which is the build machine's.
    let known = u8::try_from(priority).ok().map(Priority::try_from);
    match known {
        Some(Ok(priority)) => Ok(Some(priority)),
        _ => Err(invalid("priority", "the API has 1 to 7")),
    }
}

fn payload_of(payload: &SceBytes<4096, Heap>) -> Vec<u8> {
    payload.as_slice().to_vec()
}

fn bounded(bytes: &zenoh::bytes::ZBytes) -> Option<Bytes> {
    Bytes::from_slice(&bytes.to_bytes()).ok()
}

/// What the subscriber `subscriber` received; none when the protocol's bounds cannot carry it.
fn seen(subscriber: u64, sample: &Sample) -> Option<Observation<Entity>> {
    let encoding = sample.encoding();
    let encoding = if *encoding == Encoding::default() {
        // The default encoding is the absence of one, as the protocol states it.
        None
    } else {
        Some(SceString::from_text(&encoding.to_string()).ok()?)
    };
    let attachment = match sample.attachment() {
        Some(attachment) => Some(bounded(attachment)?),
        None => None,
    };
    let stamped = match sample.timestamp() {
        Some(stamp) => Some((
            stamp.get_time().as_u64(),
            timestamp_id(&stamp.get_id().to_le_bytes())?,
        )),
        None => None,
    };
    Some(Observation::Sample(TmpIndSamplePayload {
        subscriber,
        sample_kind: match sample.kind() {
            SampleKind::Put => TmpIndSampleSampleKind::Put,
            SampleKind::Delete => TmpIndSampleSampleKind::Delete,
        },
        keyexpr: SceString::from_text(sample.key_expr().as_str()).ok()?,
        payload: bounded(sample.payload())?,
        encoding,
        attachment,
        timestamp_time: stamped.as_ref().map(|(time, _)| *time),
        timestamp_id: stamped.map(|(_, id)| id),
        priority: Some(sample.priority() as u64),
    }))
}

/// The query the queryable `queryable` received; none when the protocol's bounds cannot carry it.
fn asked(queryable: u64, query: &Query) -> Option<Observation<Entity>> {
    let payload = match query.payload() {
        Some(payload) => Some(bounded(payload)?),
        None => None,
    };
    Some(Observation::Query {
        queryable,
        query: Entity::Query(query.clone()),
        selector: SceString::from_text(&query.selector().to_string()).ok()?,
        payload,
    })
}

/// The reply the get `get` received; none when the protocol's bounds cannot carry it.
fn answered(get: u64, reply: &Reply) -> Option<Observation<Entity>> {
    let (keyexpr, payload, is_error) = match reply.result() {
        Ok(sample) => (
            Some(SceString::from_text(sample.key_expr().as_str()).ok()?),
            sample.payload(),
            false,
        ),
        Err(error) => (None, error.payload(), true),
    };
    Some(Observation::Reply(TmpIndReplyPayload {
        get,
        keyexpr,
        payload: bounded(payload)?,
        is_error,
    }))
}

/// Queues `observation`, or counts the one that could not be made.
fn observe(observer: &Observer<Entity>, observation: Option<Observation<Entity>>) {
    match observation {
        // A full queue counts it lost, and a query it held is dropped, which ends it.
        Some(observation) => {
            observer.observe(observation);
        }
        None => observer.lose(),
    }
}

/// The longest message a session rejoins from fragments.
const MAX_MESSAGE_SIZE: &str = "transport/link/rx/max_message_size";

/// The configuration of a session of the request. Where it names an address the session keeps to
/// it: a peer or a router that is not asked to listen opens no listener of its own, and neither end
/// looks for others by multicast, so the test link carries the session under test alone.
fn config_of(request: &TmpReqSessionOpenPayload<Heap>) -> Result<Config, Failure> {
    let mode = match request.session_mode {
        TmpReqSessionOpenSessionMode::Client => "client",
        TmpReqSessionOpenSessionMode::Peer => "peer",
        TmpReqSessionOpenSessionMode::Router => "router",
    };
    let mut config = Config::default();
    let mut set = |key: &str, value: String| {
        config
            .insert_json5(key, &value)
            .map_err(|why| invalid(key, why))
    };
    set("mode", format!("{mode:?}"))?;
    if request.connect_to.is_some() || request.listen_on.is_some() {
        let endpoints = |address: &Option<SceString<255, Heap>>| {
            let address: Vec<&str> = address.iter().map(|address| address.as_str()).collect();
            format!("{address:?}")
        };
        set("connect/endpoints", endpoints(&request.connect_to))?;
        set("listen/endpoints", endpoints(&request.listen_on))?;
        set("scouting/multicast/enabled", "false".to_owned())?;
    }
    if let Some(most) = request.max_message_size {
        set(MAX_MESSAGE_SIZE, most.to_string())?;
    }
    Ok(config)
}

/// The API's calls for the service primitives.
struct ApiAdapter {
    identity: Identity,
    observer: Arc<Observer<Entity>>,
}

impl ApiAdapter {
    fn observer(&self) -> Arc<Observer<Entity>> {
        Arc::clone(&self.observer)
    }
}

impl Adapter for ApiAdapter {
    type Entity = Entity;

    fn identity(&self) -> Identity {
        self.identity.clone()
    }

    fn release(&mut self, entity: Entity) {
        // A reset asks for no answer: what could not be ended well is over all the same.
        let _ = match entity {
            Entity::Session(session) => session.close().wait(),
            Entity::Keyexpr(session, keyexpr) => session.undeclare(keyexpr).wait(),
            Entity::Publisher(publisher) => publisher.undeclare().wait(),
            Entity::Advanced(publisher) => publisher.undeclare().wait(),
            Entity::Subscriber(subscriber) => subscriber.undeclare().wait(),
            Entity::Queryable(queryable) => queryable.undeclare().wait(),
            Entity::Token(token) => token.undeclare().wait(),
            Entity::Query(_) | Entity::Get => Ok(()),
        };
    }

    fn now_ns(&self) -> u64 {
        self.observer.now_ns()
    }

    fn wait_until_ns(&mut self, instant: u64) {
        self.observer.wait_until_ns(instant);
    }

    fn session_open(
        &mut self,
        request: &TmpReqSessionOpenPayload<Heap>,
        _handle: u64,
    ) -> Result<Entity, Failure> {
        let config = config_of(request)?;
        let session = zenoh::open(config).wait().map_err(failed)?;
        Ok(Entity::Session(session))
    }

    fn session_close(&mut self, session: Entity) -> Result<(), Kept<Entity>> {
        let closed = session_of(&session).close().wait();
        closed.map_err(|why| (Some(session), failed(why)))
    }

    fn session_zid(&mut self, session: &mut Entity) -> Result<Bytes, Failure> {
        let zid = session_of(session).zid().to_le_bytes();
        Bytes::from_slice(&zid).map_err(|_| Failure::new(TmpResult::ResourcesExhausted))
    }

    fn timestamp_new(&mut self, session: &mut Entity) -> Result<(u64, Bytes), Failure> {
        let made = session_of(session).new_timestamp();
        let id = Bytes::from_slice(&made.get_id().to_le_bytes())
            .map_err(|_| Failure::new(TmpResult::ResourcesExhausted))?;
        Ok((made.get_time().as_u64(), id))
    }

    fn keyexpr_declare(
        &mut self,
        session: &mut Entity,
        request: &TmpReqKeyexprDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<Entity, Failure> {
        let session = session_of(session);
        let key = key_of(&request.keyexpr)?;
        let declared = session.declare_keyexpr(key).wait().map_err(failed)?;
        Ok(Entity::Keyexpr(session.clone(), declared))
    }

    fn keyexpr_undeclare(&mut self, keyexpr: Entity) -> Result<(), Kept<Entity>> {
        let Entity::Keyexpr(session, keyexpr) = keyexpr else {
            unreachable!("{KIND}");
        };
        session.undeclare(keyexpr).wait().map_err(over)
    }

    fn publisher_declare(
        &mut self,
        session: &mut Entity,
        request: &TmpReqPublisherDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<Entity, Failure> {
        let priority = priority_of(request.priority)?;
        let mut declared = session_of(session).declare_publisher(key_of(&request.keyexpr)?);
        if let Some(priority) = priority {
            declared = declared.priority(priority);
        }
        if let Some(congestion) = request.congestion {
            declared = declared.congestion_control(match congestion {
                TmpReqPublisherDeclareCongestion::Drop => CongestionControl::Drop,
                TmpReqPublisherDeclareCongestion::Block => CongestionControl::Block,
            });
        }
        if let Some(express) = request.express {
            declared = declared.express(express);
        }
        if let Some(reliability) = request.reliability {
            declared = declared.reliability(match reliability {
                TmpReqPublisherDeclareReliability::Reliable => Reliability::Reliable,
                TmpReqPublisherDeclareReliability::BestEffort => Reliability::BestEffort,
            });
        }
        if request.advanced == Some(true) {
            let declared = declared.advanced().wait().map_err(failed)?;
            return Ok(Entity::Advanced(Box::new(declared)));
        }
        declared.wait().map(Entity::Publisher).map_err(failed)
    }

    fn publisher_undeclare(&mut self, publisher: Entity) -> Result<(), Kept<Entity>> {
        match publisher {
            Entity::Publisher(publisher) => publisher.undeclare().wait().map_err(over),
            Entity::Advanced(publisher) => publisher.undeclare().wait().map_err(over),
            _ => unreachable!("{KIND}"),
        }
    }

    fn publisher_put(
        &mut self,
        publisher: &mut Entity,
        request: &TmpReqPublisherPutPayload<Heap>,
    ) -> Result<(), Failure> {
        let payload = payload_of(&request.payload);
        // The default encoding is the absence of one, as the protocol states it.
        let encoding = match &request.encoding {
            Some(encoding) => Encoding::from(encoding.as_str()),
            None => Encoding::default(),
        };
        match publisher {
            Entity::Publisher(publisher) => {
                publish!(publisher.put(payload).encoding(encoding), request)
            }
            Entity::Advanced(publisher) => {
                publish!(publisher.put(payload).encoding(encoding), request)
            }
            _ => unreachable!("{KIND}"),
        }
    }

    fn publisher_delete(
        &mut self,
        publisher: &mut Entity,
        request: &TmpReqPublisherDeletePayload<Heap>,
    ) -> Result<(), Failure> {
        match publisher {
            Entity::Publisher(publisher) => publish!(publisher.delete(), request),
            Entity::Advanced(publisher) => publish!(publisher.delete(), request),
            _ => unreachable!("{KIND}"),
        }
    }

    fn session_put(
        &mut self,
        session: &mut Entity,
        request: &TmpReqSessionPutPayload<Heap>,
    ) -> Result<(), Failure> {
        let priority = priority_of(request.priority)?;
        let key = key_of(&request.keyexpr)?;
        let mut put = session_of(session).put(key, payload_of(&request.payload));
        if let Some(encoding) = &request.encoding {
            put = put.encoding(encoding.as_str());
        }
        if let Some(attachment) = &request.attachment {
            put = put.attachment(payload_of(attachment));
        }
        if let Some(priority) = priority {
            put = put.priority(priority);
        }
        if let Some(congestion) = request.congestion {
            put = put.congestion_control(match congestion {
                TmpReqSessionPutCongestion::Drop => CongestionControl::Drop,
                TmpReqSessionPutCongestion::Block => CongestionControl::Block,
            });
        }
        if let Some(express) = request.express {
            put = put.express(express);
        }
        put.wait().map_err(failed)
    }

    fn session_delete(
        &mut self,
        session: &mut Entity,
        request: &TmpReqSessionDeletePayload<Heap>,
    ) -> Result<(), Failure> {
        let key = key_of(&request.keyexpr)?;
        session_of(session).delete(key).wait().map_err(failed)
    }

    fn subscriber_declare(
        &mut self,
        session: &mut Entity,
        request: &TmpReqSubscriberDeclarePayload<Heap>,
        handle: u64,
    ) -> Result<Entity, Failure> {
        let observer = self.observer();
        let mut declared = session_of(session)
            .declare_subscriber(key_of(&request.keyexpr)?)
            .callback(move |sample| observe(&observer, seen(handle, &sample)));
        if let Some(locality) = request.locality {
            declared = declared.allowed_origin(match locality {
                TmpReqSubscriberDeclareLocality::AnyLocality => Locality::Any,
                TmpReqSubscriberDeclareLocality::SessionLocal => Locality::SessionLocal,
                TmpReqSubscriberDeclareLocality::Remote => Locality::Remote,
            });
        }
        declared.wait().map(Entity::Subscriber).map_err(failed)
    }

    fn subscriber_undeclare(&mut self, subscriber: Entity) -> Result<(), Kept<Entity>> {
        let Entity::Subscriber(subscriber) = subscriber else {
            unreachable!("{KIND}");
        };
        subscriber.undeclare().wait().map_err(over)
    }

    fn queryable_declare(
        &mut self,
        session: &mut Entity,
        request: &TmpReqQueryableDeclarePayload<Heap>,
        handle: u64,
    ) -> Result<Entity, Failure> {
        let observer = self.observer();
        let declared = session_of(session)
            .declare_queryable(key_of(&request.keyexpr)?)
            .callback(move |query| observe(&observer, asked(handle, &query)))
            .complete(request.complete.unwrap_or(false))
            .wait();
        declared.map(Entity::Queryable).map_err(failed)
    }

    fn queryable_undeclare(&mut self, queryable: Entity) -> Result<(), Kept<Entity>> {
        let Entity::Queryable(queryable) = queryable else {
            unreachable!("{KIND}");
        };
        queryable.undeclare().wait().map_err(over)
    }

    fn query_reply(
        &mut self,
        query: &mut Entity,
        request: &TmpReqQueryReplyPayload<Heap>,
    ) -> Result<(), Failure> {
        let Entity::Query(query) = query else {
            unreachable!("{KIND}");
        };
        let payload = payload_of(&request.payload);
        if request.is_error == Some(true) {
            if request.keyexpr.is_some() {
                return Err(unsupported("keyexpr: an error reply names none"));
            }
            return query.reply_err(payload).wait().map_err(failed);
        }
        let key = match &request.keyexpr {
            Some(keyexpr) => key_of(keyexpr)?,
            None => query.key_expr().clone().into_owned(),
        };
        let attachment = request.attachment.as_ref().map(payload_of);
        if request.sample_kind == Some(TmpReqQueryReplySampleKind::Delete) {
            let reply = query.reply_del(key).attachment(attachment);
            return reply.wait().map_err(failed);
        }
        let reply = query.reply(key, payload).attachment(attachment);
        reply.wait().map_err(failed)
    }

    /// The last reference to a query, dropped, sends its final reply.
    fn query_end(&mut self, query: Entity) -> Result<(), Kept<Entity>> {
        drop(query);
        Ok(())
    }

    fn get(
        &mut self,
        session: &mut Entity,
        request: &TmpReqGetPayload<Heap>,
        handle: u64,
    ) -> Result<Entity, Failure> {
        let (observer, ended) = (self.observer(), self.observer());
        let mut get = session_of(session)
            .get(request.selector.as_str())
            .with(CallbackDrop {
                callback: move |reply: Reply| observe(&observer, answered(handle, &reply)),
                drop: move || observe(&ended, Some(Observation::ReplyEnd { get: handle })),
            });
        if let Some(target) = request.target {
            get = get.target(match target {
                TmpReqGetTarget::BestMatching => QueryTarget::BestMatching,
                TmpReqGetTarget::AllMatching => QueryTarget::All,
                TmpReqGetTarget::AllComplete => QueryTarget::AllComplete,
            });
        }
        if let Some(consolidation) = request.consolidation {
            get = get.consolidation(match consolidation {
                TmpReqGetConsolidation::Auto => ConsolidationMode::Auto,
                TmpReqGetConsolidation::NoConsolidation => ConsolidationMode::None,
                TmpReqGetConsolidation::Monotonic => ConsolidationMode::Monotonic,
                TmpReqGetConsolidation::Latest => ConsolidationMode::Latest,
            });
        }
        if let Some(milliseconds) = request.query_timeout {
            get = get.timeout(Duration::from_millis(milliseconds));
        }
        if let Some(payload) = &request.payload {
            get = get.payload(payload_of(payload));
        }
        get.wait().map(|()| Entity::Get).map_err(failed)
    }

    fn token_declare(
        &mut self,
        session: &mut Entity,
        request: &TmpReqTokenDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<Entity, Failure> {
        let key = key_of(&request.keyexpr)?;
        let declared = session_of(session).liveliness().declare_token(key).wait();
        declared.map(Entity::Token).map_err(failed)
    }

    fn token_undeclare(&mut self, token: Entity) -> Result<(), Kept<Entity>> {
        let Entity::Token(token) = token else {
            unreachable!("{KIND}");
        };
        token.undeclare().wait().map_err(over)
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (address, implementation, digest) = match arguments.as_slice() {
        [address, implementation] => (address, implementation, None),
        [address, implementation, digest] => (address, implementation, Some(digest)),
        _ => {
            eprintln!("usage: ut-zenoh <tmp-listen-address> <implementation> [<statement-digest>]");
            return ExitCode::from(2);
        }
    };
    let observer = Arc::new(Observer::new(QUEUE_CAPACITY));
    let adapter = ApiAdapter {
        identity: Identity {
            implementation: text(implementation),
            abi: None,
            statement_digest: digest.map(|digest| text(digest)),
            pics: None,
            statement_holds: true,
        },
        observer: Arc::clone(&observer),
    };
    match listen_and_serve(address, adapter, &observer) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("ut-zenoh: {why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked_open(connect_to: Option<&str>) -> TmpReqSessionOpenPayload<Heap> {
        TmpReqSessionOpenPayload {
            session_mode: TmpReqSessionOpenSessionMode::Peer,
            connect_to: connect_to.map(text),
            listen_on: None,
            max_message_size: None,
        }
    }

    fn read(config: &Config, key: &str) -> String {
        config.get_json(key).expect("a key of the configuration")
    }

    #[test]
    fn a_session_that_names_an_address_keeps_to_it() {
        let config = config_of(&asked_open(Some("tcp/192.0.2.1:7447"))).expect("a configuration");
        assert_eq!(read(&config, "mode"), r#""peer""#);
        assert_eq!(
            read(&config, "connect/endpoints"),
            r#"["tcp/192.0.2.1:7447"]"#
        );
        assert_eq!(read(&config, "listen/endpoints"), "[]");
        assert_eq!(read(&config, "scouting/multicast/enabled"), "false");
    }

    #[test]
    fn a_session_that_names_none_has_the_default_configuration() {
        let config = config_of(&asked_open(None)).expect("a configuration");
        let default = Config::default();
        for key in [
            "connect/endpoints",
            "listen/endpoints",
            "scouting",
            MAX_MESSAGE_SIZE,
        ] {
            assert_eq!(read(&config, key), read(&default, key), "{key}");
        }
    }

    #[test]
    fn a_session_takes_the_largest_message_it_is_told() {
        let config = config_of(&TmpReqSessionOpenPayload {
            max_message_size: Some(2000),
            ..asked_open(None)
        })
        .expect("a configuration");
        assert_eq!(read(&config, MAX_MESSAGE_SIZE), "2000");
    }

    #[test]
    fn an_address_that_is_none_is_refused_by_its_key() {
        let refused = config_of(&asked_open(Some("no address"))).expect_err("refused");
        assert_eq!(refused.result, TmpResult::InvalidArgument);
        let detail = refused.detail.expect("why");
        assert!(
            detail.as_str().starts_with("connect/endpoints: "),
            "{}",
            detail.as_str()
        );
    }

    #[test]
    fn a_priority_the_api_has_not_is_refused_by_its_name() {
        for outside in [0, 8, 256] {
            let refused = priority_of(Some(outside)).expect_err("refused");
            assert_eq!(refused, invalid("priority", "the API has 1 to 7"));
        }
        assert_eq!(priority_of(None).expect("none asked"), None);
        assert_eq!(
            priority_of(Some(7)).expect("a priority"),
            Some(Priority::Background)
        );
    }
}
