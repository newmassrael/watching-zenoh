// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The adapter whose calls are the C functions of a program of the implementation's API family
//! (`include/wz_conformance_ut.h`), and the functions its callbacks report through.
//!
//! The program's functions answer with a result of the protocol and may say why; the library holds
//! every rule of the protocol and hands the program only entities it made, so a function never sees
//! a handle. Each field the protocol states in a request is passed as the header writes it: a text
//! NUL-terminated, a byte string a pointer and a length, an absent one NULL, an absent number -1.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::ptr;
use std::sync::Arc;

use sce_forge_runtime::portable::{Heap, SceBytes, SceString};
use wz_conformance_ut::executor::{
    text, timestamp_id, Adapter, Bytes, Failure, Identity, Kept, Observation,
};
use wz_conformance_ut::tmp::tmp_ind_reply::TmpIndReplyPayload;
use wz_conformance_ut::tmp::tmp_ind_sample::TmpIndSamplePayload;
use wz_conformance_ut::tmp::tmp_ind_sample_sample_kind::TmpIndSampleSampleKind;
use wz_conformance_ut::tmp::tmp_req_get::TmpReqGetPayload;
use wz_conformance_ut::tmp::tmp_req_keyexpr_declare::TmpReqKeyexprDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_declare::TmpReqPublisherDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_delete::TmpReqPublisherDeletePayload;
use wz_conformance_ut::tmp::tmp_req_publisher_put::TmpReqPublisherPutPayload;
use wz_conformance_ut::tmp::tmp_req_query_reply::TmpReqQueryReplyPayload;
use wz_conformance_ut::tmp::tmp_req_queryable_declare::TmpReqQueryableDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_session_delete::TmpReqSessionDeletePayload;
use wz_conformance_ut::tmp::tmp_req_session_open::TmpReqSessionOpenPayload;
use wz_conformance_ut::tmp::tmp_req_session_put::TmpReqSessionPutPayload;
use wz_conformance_ut::tmp::tmp_req_subscriber_declare::TmpReqSubscriberDeclarePayload;
use wz_conformance_ut::tmp::tmp_req_token_declare::TmpReqTokenDeclarePayload;
use wz_conformance_ut::tmp::tmp_result::TmpResult;

use crate::observer::Observer;

/// The kinds of entity, as the program's `release` is told them (`WZUT_SESSION` ...).
pub mod kind {
    pub const SESSION: u8 = 0;
    pub const KEYEXPR: u8 = 1;
    pub const PUBLISHER: u8 = 2;
    pub const SUBSCRIBER: u8 = 3;
    pub const QUERYABLE: u8 = 4;
    pub const QUERY: u8 = 5;
    pub const GET: u8 = 6;
    pub const TOKEN: u8 = 7;
}

/// `wzut_observer`: what the program's callbacks report to, an [`Observer`] of [`CEntity`].
#[repr(C)]
pub struct WzutObserver {
    _opaque: [u8; 0],
}

/// `wzut_bytes`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct WzutBytes {
    pub data: *const u8,
    pub len: usize,
}

/// `wzut_detail`.
#[repr(C)]
pub struct WzutDetail {
    pub text: [c_char; 256],
}

/// `wzut_session_open`.
#[repr(C)]
pub struct WzutSessionOpen {
    pub mode: u8,
    pub connect_to: *const c_char,
    pub listen_on: *const c_char,
    pub max_message_size: i64,
}

/// `wzut_publisher_declare`.
#[repr(C)]
pub struct WzutPublisherDeclare {
    pub keyexpr: *const c_char,
    pub priority: i32,
    pub congestion: i8,
    pub express: i8,
    pub reliability: i8,
    pub advanced: i8,
}

/// `wzut_publisher_put`.
#[repr(C)]
pub struct WzutPublisherPut {
    pub payload: WzutBytes,
    pub encoding: *const c_char,
    pub attachment: WzutBytes,
    pub timestamp_time: u64,
    pub timestamp_id: WzutBytes,
}

/// `wzut_publisher_delete`.
#[repr(C)]
pub struct WzutPublisherDelete {
    pub attachment: WzutBytes,
    pub timestamp_time: u64,
    pub timestamp_id: WzutBytes,
}

/// `wzut_session_put`.
#[repr(C)]
pub struct WzutSessionPut {
    pub keyexpr: *const c_char,
    pub payload: WzutBytes,
    pub encoding: *const c_char,
    pub attachment: WzutBytes,
    pub priority: i32,
    pub congestion: i8,
    pub express: i8,
}

/// `wzut_subscriber_declare`.
#[repr(C)]
pub struct WzutSubscriberDeclare {
    pub keyexpr: *const c_char,
    pub locality: i8,
}

/// `wzut_queryable_declare`.
#[repr(C)]
pub struct WzutQueryableDeclare {
    pub keyexpr: *const c_char,
    pub complete: i8,
}

/// `wzut_query_reply`.
#[repr(C)]
pub struct WzutQueryReply {
    pub keyexpr: *const c_char,
    pub payload: WzutBytes,
    pub is_error: i8,
    pub sample_kind: i8,
    pub attachment: WzutBytes,
}

/// `wzut_get`.
#[repr(C)]
pub struct WzutGet {
    pub selector: *const c_char,
    pub target: i8,
    pub consolidation: i8,
    pub query_timeout_ms: i64,
    pub payload: WzutBytes,
}

/// `wzut_sample`.
#[repr(C)]
pub struct WzutSample {
    pub sample_kind: u8,
    pub keyexpr: WzutBytes,
    pub payload: WzutBytes,
    pub encoding: WzutBytes,
    pub attachment: WzutBytes,
    pub timestamp_time: u64,
    pub timestamp_id: WzutBytes,
    pub priority: i32,
}

type Ctx = *mut c_void;
type Out = *mut *mut c_void;
/// A function that ends the entity at its second argument, and writes NULL there when the entity
/// is over though it answers anything but ok.
type End = unsafe extern "C" fn(Ctx, *mut *mut c_void, Detail) -> c_int;
type Detail = *mut WzutDetail;

/// `wzut_adapter`: the program's functions, any but `release` NULL where the program has none.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WzutAdapter {
    pub context: Ctx,
    pub session_open: Option<
        unsafe extern "C" fn(
            Ctx,
            *mut WzutObserver,
            u64,
            *const WzutSessionOpen,
            Out,
            Detail,
        ) -> c_int,
    >,
    pub session_close: Option<End>,
    pub session_zid:
        Option<unsafe extern "C" fn(Ctx, *mut c_void, *mut u8, *mut usize, Detail) -> c_int>,
    pub timestamp_new: Option<
        unsafe extern "C" fn(Ctx, *mut c_void, *mut u64, *mut u8, *mut usize, Detail) -> c_int,
    >,
    pub keyexpr_declare:
        Option<unsafe extern "C" fn(Ctx, *mut c_void, *const c_char, Out, Detail) -> c_int>,
    pub keyexpr_undeclare: Option<End>,
    pub publisher_declare: Option<
        unsafe extern "C" fn(Ctx, *mut c_void, *const WzutPublisherDeclare, Out, Detail) -> c_int,
    >,
    pub publisher_undeclare: Option<End>,
    pub publisher_put:
        Option<unsafe extern "C" fn(Ctx, *mut c_void, *const WzutPublisherPut, Detail) -> c_int>,
    pub publisher_delete:
        Option<unsafe extern "C" fn(Ctx, *mut c_void, *const WzutPublisherDelete, Detail) -> c_int>,
    pub session_put:
        Option<unsafe extern "C" fn(Ctx, *mut c_void, *const WzutSessionPut, Detail) -> c_int>,
    pub session_delete:
        Option<unsafe extern "C" fn(Ctx, *mut c_void, *const c_char, Detail) -> c_int>,
    pub subscriber_declare: Option<
        unsafe extern "C" fn(
            Ctx,
            *mut c_void,
            *mut WzutObserver,
            u64,
            *const WzutSubscriberDeclare,
            Out,
            Detail,
        ) -> c_int,
    >,
    pub subscriber_undeclare: Option<End>,
    pub queryable_declare: Option<
        unsafe extern "C" fn(
            Ctx,
            *mut c_void,
            *mut WzutObserver,
            u64,
            *const WzutQueryableDeclare,
            Out,
            Detail,
        ) -> c_int,
    >,
    pub queryable_undeclare: Option<End>,
    pub query_reply:
        Option<unsafe extern "C" fn(Ctx, *mut c_void, *const WzutQueryReply, Detail) -> c_int>,
    pub query_end: Option<End>,
    pub get: Option<
        unsafe extern "C" fn(
            Ctx,
            *mut c_void,
            *mut WzutObserver,
            u64,
            *const WzutGet,
            Out,
            Detail,
        ) -> c_int,
    >,
    pub token_declare:
        Option<unsafe extern "C" fn(Ctx, *mut c_void, *const c_char, Out, Detail) -> c_int>,
    pub token_undeclare: Option<End>,
    pub release: Option<unsafe extern "C" fn(Ctx, u8, *mut c_void)>,
}

/// One entity the program made: its kind and the program's own pointer for it.
#[derive(Debug, PartialEq, Eq)]
pub struct CEntity {
    kind: u8,
    pointer: *mut c_void,
}

// SAFETY: the pointer is the program's handle of an entity, which the header lets any thread hand
// back; the library never reads through it.
unsafe impl Send for CEntity {}

impl CEntity {
    /// The kind the program's `release` is told.
    pub fn kind(&self) -> u8 {
        self.kind
    }

    /// The program's own pointer for the entity.
    pub fn pointer(&self) -> *mut c_void {
        self.pointer
    }
}

/// Why a program's adapter cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// It has no `release`, and an entity a reset takes back could not be returned.
    NoRelease,
}

/// The adapter of a C program.
pub struct CAdapter {
    functions: WzutAdapter,
    identity: Identity,
    observer: Arc<Observer<CEntity>>,
}

impl CAdapter {
    /// The program's `functions`, which say `identity` of themselves, reporting to `observer`.
    pub fn new(
        functions: WzutAdapter,
        identity: Identity,
        observer: Arc<Observer<CEntity>>,
    ) -> Result<Self, Refused> {
        if functions.release.is_none() {
            return Err(Refused::NoRelease);
        }
        Ok(CAdapter {
            functions,
            identity,
            observer,
        })
    }

    fn observer_pointer(&self) -> *mut WzutObserver {
        Arc::as_ptr(&self.observer).cast_mut().cast()
    }

    /// Makes an entity of `kind` by `call`, which the program answers and gives its pointer.
    fn make(kind: u8, call: impl FnOnce(Out, Detail) -> c_int) -> Result<CEntity, Failure> {
        let mut made: *mut c_void = ptr::null_mut();
        answered(|detail| call(&mut made, detail))?;
        if made.is_null() {
            return Err(Failure::with_detail(
                TmpResult::Failed,
                "the adapter answered ok and made no entity",
            ));
        }
        Ok(CEntity {
            kind,
            pointer: made,
        })
    }

    /// Ends `entity` by `call`; the entity is handed back when the program answers anything but
    /// ok, unless it wrote NULL in the entity's place: the entity is then over all the same.
    fn end(&self, entity: CEntity, call: Option<End>) -> Result<(), Kept<CEntity>> {
        let Some(call) = call else {
            return Err((Some(entity), Failure::unsupported()));
        };
        let context = self.functions.context;
        let CEntity { kind, mut pointer } = entity;
        // SAFETY: the program's function, called with its context and the place of an entity it
        // made.
        answered(|detail| unsafe { call(context, &mut pointer, detail) }).map_err(|failure| {
            let kept = (!pointer.is_null()).then_some(CEntity { kind, pointer });
            (kept, failure)
        })
    }
}

/// The program's answer to one call: ok, or its result and what it wrote of why.
fn answered(call: impl FnOnce(Detail) -> c_int) -> Result<(), Failure> {
    let mut detail = WzutDetail { text: [0; 256] };
    let code = call(&mut detail);
    if code == 0 {
        return Ok(());
    }
    // The text is the program's: read to its first NUL, or to the end of the buffer.
    let bytes: Vec<u8> = detail
        .text
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    let said = String::from_utf8_lossy(&bytes);
    let Some(result) = result_of(code) else {
        return Err(Failure::with_detail(
            TmpResult::Failed,
            &format!("the adapter answered {code}, no result of the protocol: {said}"),
        ));
    };
    Err(if said.is_empty() {
        Failure::new(result)
    } else {
        Failure::with_detail(result, &said)
    })
}

/// The result of an adapter's answer: the results a primitive can have, `ok` aside.
fn result_of(code: c_int) -> Option<TmpResult> {
    Some(match code {
        1 => TmpResult::Unsupported,
        2 => TmpResult::InvalidArgument,
        3 => TmpResult::UnknownHandle,
        4 => TmpResult::TimedOut,
        5 => TmpResult::Failed,
        6 => TmpResult::ResourcesExhausted,
        _ => return None,
    })
}

/// A text the program is handed, NUL-terminated.
fn c_text(value: &str) -> Result<CString, Failure> {
    CString::new(value)
        .map_err(|_| Failure::with_detail(TmpResult::InvalidArgument, "a text holds a NUL byte"))
}

fn c_optional_text<const N: usize>(
    value: &Option<SceString<N, Heap>>,
) -> Result<Option<CString>, Failure> {
    value
        .as_ref()
        .map(|value| c_text(value.as_str()))
        .transpose()
}

fn pointer_of(value: &Option<CString>) -> *const c_char {
    value.as_ref().map_or(ptr::null(), |value| value.as_ptr())
}

fn c_bytes<const N: usize>(value: &SceBytes<N, Heap>) -> WzutBytes {
    WzutBytes {
        data: value.as_slice().as_ptr(),
        len: value.len(),
    }
}

fn c_optional_bytes<const N: usize>(value: &Option<SceBytes<N, Heap>>) -> WzutBytes {
    value.as_ref().map_or(
        WzutBytes {
            data: ptr::null(),
            len: 0,
        },
        c_bytes,
    )
}

/// An optional number as the header has one, -1 when absent; `what` names it in a refusal.
fn c_number(value: Option<u64>, what: &str) -> Result<i64, Failure> {
    value.map_or(Ok(-1), |number| {
        i64::try_from(number).map_err(|_| {
            Failure::with_detail(TmpResult::InvalidArgument, &format!("{what}: past i64"))
        })
    })
}

/// The `len` bytes of a node's id a program wrote into `id`.
fn written_id(id: &[u8; 16], len: usize) -> Result<Bytes, Failure> {
    let id = id.get(..len).ok_or_else(|| {
        Failure::with_detail(
            TmpResult::Failed,
            "the adapter wrote a zenoh id past 16 bytes",
        )
    })?;
    Bytes::from_slice(id).map_err(|_| Failure::new(TmpResult::ResourcesExhausted))
}

fn c_flag(value: Option<bool>) -> i8 {
    value.map_or(-1, i8::from)
}

fn c_code(value: Option<u8>) -> i8 {
    // Every coded field of the protocol has fewer than 128 values.
    value.map_or(-1, |code| code as i8)
}

fn c_priority(value: Option<u64>) -> Result<i32, Failure> {
    value.map_or(Ok(-1), |priority| {
        i32::try_from(priority).map_err(|_| {
            Failure::with_detail(
                TmpResult::InvalidArgument,
                "a priority past any the API has",
            )
        })
    })
}

impl Adapter for CAdapter {
    type Entity = CEntity;

    fn identity(&self) -> Identity {
        self.identity.clone()
    }

    fn release(&mut self, entity: CEntity) {
        if let Some(release) = self.functions.release {
            // SAFETY: the program's release, with its context and an entity it made, which is
            // handed back once.
            unsafe { release(self.functions.context, entity.kind, entity.pointer) }
        }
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
        handle: u64,
    ) -> Result<CEntity, Failure> {
        let Some(open) = self.functions.session_open else {
            return Err(Failure::unsupported());
        };
        let connect_to = c_optional_text(&request.connect_to)?;
        let listen_on = c_optional_text(&request.listen_on)?;
        let open_request = WzutSessionOpen {
            mode: request.session_mode as u8,
            connect_to: pointer_of(&connect_to),
            listen_on: pointer_of(&listen_on),
            max_message_size: c_number(request.max_message_size, "max-message-size")?,
        };
        let (context, observer) = (self.functions.context, self.observer_pointer());
        Self::make(kind::SESSION, |out, detail| {
            // SAFETY: the program's function; every pointer lives for the call.
            unsafe { open(context, observer, handle, &open_request, out, detail) }
        })
    }

    fn session_close(&mut self, session: CEntity) -> Result<(), Kept<CEntity>> {
        self.end(session, self.functions.session_close)
    }

    fn session_zid(&mut self, session: &mut CEntity) -> Result<Bytes, Failure> {
        let Some(zid) = self.functions.session_zid else {
            return Err(Failure::unsupported());
        };
        let mut id = [0u8; 16];
        let mut len = 0usize;
        let context = self.functions.context;
        // SAFETY: the program's function, with 16 bytes to write and their count.
        answered(|detail| unsafe {
            zid(context, session.pointer, id.as_mut_ptr(), &mut len, detail)
        })?;
        written_id(&id, len)
    }

    fn timestamp_new(&mut self, session: &mut CEntity) -> Result<(u64, Bytes), Failure> {
        let Some(make) = self.functions.timestamp_new else {
            return Err(Failure::unsupported());
        };
        let mut time = 0u64;
        let mut id = [0u8; 16];
        let mut len = 0usize;
        let context = self.functions.context;
        // SAFETY: the program's function, with a time, 16 bytes and their count to write.
        answered(|detail| unsafe {
            make(
                context,
                session.pointer,
                &mut time,
                id.as_mut_ptr(),
                &mut len,
                detail,
            )
        })?;
        Ok((time, written_id(&id, len)?))
    }

    fn keyexpr_declare(
        &mut self,
        session: &mut CEntity,
        request: &TmpReqKeyexprDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<CEntity, Failure> {
        let Some(declare) = self.functions.keyexpr_declare else {
            return Err(Failure::unsupported());
        };
        let keyexpr = c_text(request.keyexpr.as_str())?;
        let context = self.functions.context;
        Self::make(kind::KEYEXPR, |out, detail| {
            // SAFETY: the program's function; every pointer lives for the call.
            unsafe { declare(context, session.pointer, keyexpr.as_ptr(), out, detail) }
        })
    }

    fn keyexpr_undeclare(&mut self, keyexpr: CEntity) -> Result<(), Kept<CEntity>> {
        self.end(keyexpr, self.functions.keyexpr_undeclare)
    }

    fn publisher_declare(
        &mut self,
        session: &mut CEntity,
        request: &TmpReqPublisherDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<CEntity, Failure> {
        let Some(declare) = self.functions.publisher_declare else {
            return Err(Failure::unsupported());
        };
        let keyexpr = c_text(request.keyexpr.as_str())?;
        let declare_request = WzutPublisherDeclare {
            keyexpr: keyexpr.as_ptr(),
            priority: c_priority(request.priority)?,
            congestion: c_code(request.congestion.map(|c| c as u8)),
            express: c_flag(request.express),
            reliability: c_code(request.reliability.map(|r| r as u8)),
            advanced: c_flag(request.advanced),
        };
        let context = self.functions.context;
        Self::make(kind::PUBLISHER, |out, detail| {
            // SAFETY: the program's function; every pointer lives for the call.
            unsafe { declare(context, session.pointer, &declare_request, out, detail) }
        })
    }

    fn publisher_undeclare(&mut self, publisher: CEntity) -> Result<(), Kept<CEntity>> {
        self.end(publisher, self.functions.publisher_undeclare)
    }

    fn publisher_put(
        &mut self,
        publisher: &mut CEntity,
        request: &TmpReqPublisherPutPayload<Heap>,
    ) -> Result<(), Failure> {
        let Some(put) = self.functions.publisher_put else {
            return Err(Failure::unsupported());
        };
        let encoding = c_optional_text(&request.encoding)?;
        let put_request = WzutPublisherPut {
            payload: c_bytes(&request.payload),
            encoding: pointer_of(&encoding),
            attachment: c_optional_bytes(&request.attachment),
            timestamp_time: request.timestamp_time.unwrap_or_default(),
            timestamp_id: c_optional_bytes(&request.timestamp_id),
        };
        let context = self.functions.context;
        // SAFETY: the program's function; every pointer lives for the call.
        answered(|detail| unsafe { put(context, publisher.pointer, &put_request, detail) })
    }

    fn publisher_delete(
        &mut self,
        publisher: &mut CEntity,
        request: &TmpReqPublisherDeletePayload<Heap>,
    ) -> Result<(), Failure> {
        let Some(delete) = self.functions.publisher_delete else {
            return Err(Failure::unsupported());
        };
        let delete_request = WzutPublisherDelete {
            attachment: c_optional_bytes(&request.attachment),
            timestamp_time: request.timestamp_time.unwrap_or_default(),
            timestamp_id: c_optional_bytes(&request.timestamp_id),
        };
        let context = self.functions.context;
        // SAFETY: the program's function; every pointer lives for the call.
        answered(|detail| unsafe { delete(context, publisher.pointer, &delete_request, detail) })
    }

    fn session_put(
        &mut self,
        session: &mut CEntity,
        request: &TmpReqSessionPutPayload<Heap>,
    ) -> Result<(), Failure> {
        let Some(put) = self.functions.session_put else {
            return Err(Failure::unsupported());
        };
        let keyexpr = c_text(request.keyexpr.as_str())?;
        let encoding = c_optional_text(&request.encoding)?;
        let put_request = WzutSessionPut {
            keyexpr: keyexpr.as_ptr(),
            payload: c_bytes(&request.payload),
            encoding: pointer_of(&encoding),
            attachment: c_optional_bytes(&request.attachment),
            priority: c_priority(request.priority)?,
            congestion: c_code(request.congestion.map(|c| c as u8)),
            express: c_flag(request.express),
        };
        let context = self.functions.context;
        // SAFETY: the program's function; every pointer lives for the call.
        answered(|detail| unsafe { put(context, session.pointer, &put_request, detail) })
    }

    fn session_delete(
        &mut self,
        session: &mut CEntity,
        request: &TmpReqSessionDeletePayload<Heap>,
    ) -> Result<(), Failure> {
        let Some(delete) = self.functions.session_delete else {
            return Err(Failure::unsupported());
        };
        let keyexpr = c_text(request.keyexpr.as_str())?;
        let context = self.functions.context;
        // SAFETY: the program's function; every pointer lives for the call.
        answered(|detail| unsafe { delete(context, session.pointer, keyexpr.as_ptr(), detail) })
    }

    fn subscriber_declare(
        &mut self,
        session: &mut CEntity,
        request: &TmpReqSubscriberDeclarePayload<Heap>,
        handle: u64,
    ) -> Result<CEntity, Failure> {
        let Some(declare) = self.functions.subscriber_declare else {
            return Err(Failure::unsupported());
        };
        let keyexpr = c_text(request.keyexpr.as_str())?;
        let declare_request = WzutSubscriberDeclare {
            keyexpr: keyexpr.as_ptr(),
            locality: c_code(request.locality.map(|l| l as u8)),
        };
        let (context, observer) = (self.functions.context, self.observer_pointer());
        Self::make(kind::SUBSCRIBER, |out, detail| {
            // SAFETY: the program's function; every pointer lives for the call, the observer for
            // as long as the entity.
            unsafe {
                declare(
                    context,
                    session.pointer,
                    observer,
                    handle,
                    &declare_request,
                    out,
                    detail,
                )
            }
        })
    }

    fn subscriber_undeclare(&mut self, subscriber: CEntity) -> Result<(), Kept<CEntity>> {
        self.end(subscriber, self.functions.subscriber_undeclare)
    }

    fn queryable_declare(
        &mut self,
        session: &mut CEntity,
        request: &TmpReqQueryableDeclarePayload<Heap>,
        handle: u64,
    ) -> Result<CEntity, Failure> {
        let Some(declare) = self.functions.queryable_declare else {
            return Err(Failure::unsupported());
        };
        let keyexpr = c_text(request.keyexpr.as_str())?;
        let declare_request = WzutQueryableDeclare {
            keyexpr: keyexpr.as_ptr(),
            complete: c_flag(request.complete),
        };
        let (context, observer) = (self.functions.context, self.observer_pointer());
        Self::make(kind::QUERYABLE, |out, detail| {
            // SAFETY: the program's function; every pointer lives for the call, the observer for
            // as long as the entity.
            unsafe {
                declare(
                    context,
                    session.pointer,
                    observer,
                    handle,
                    &declare_request,
                    out,
                    detail,
                )
            }
        })
    }

    fn queryable_undeclare(&mut self, queryable: CEntity) -> Result<(), Kept<CEntity>> {
        self.end(queryable, self.functions.queryable_undeclare)
    }

    fn query_reply(
        &mut self,
        query: &mut CEntity,
        request: &TmpReqQueryReplyPayload<Heap>,
    ) -> Result<(), Failure> {
        let Some(reply) = self.functions.query_reply else {
            return Err(Failure::unsupported());
        };
        let keyexpr = c_optional_text(&request.keyexpr)?;
        let reply_request = WzutQueryReply {
            keyexpr: pointer_of(&keyexpr),
            payload: c_bytes(&request.payload),
            is_error: c_flag(request.is_error),
            sample_kind: c_code(request.sample_kind.map(|kind| kind as u8)),
            attachment: c_optional_bytes(&request.attachment),
        };
        let context = self.functions.context;
        // SAFETY: the program's function; every pointer lives for the call.
        answered(|detail| unsafe { reply(context, query.pointer, &reply_request, detail) })
    }

    fn query_end(&mut self, query: CEntity) -> Result<(), Kept<CEntity>> {
        self.end(query, self.functions.query_end)
    }

    fn get(
        &mut self,
        session: &mut CEntity,
        request: &TmpReqGetPayload<Heap>,
        handle: u64,
    ) -> Result<CEntity, Failure> {
        let Some(get) = self.functions.get else {
            return Err(Failure::unsupported());
        };
        let selector = c_text(request.selector.as_str())?;
        let get_request = WzutGet {
            selector: selector.as_ptr(),
            target: c_code(request.target.map(|t| t as u8)),
            consolidation: c_code(request.consolidation.map(|c| c as u8)),
            query_timeout_ms: c_number(request.query_timeout, "query-timeout")?,
            payload: c_optional_bytes(&request.payload),
        };
        let (context, observer) = (self.functions.context, self.observer_pointer());
        Self::make(kind::GET, |out, detail| {
            // SAFETY: the program's function; every pointer lives for the call, the observer for
            // as long as the entity.
            unsafe {
                get(
                    context,
                    session.pointer,
                    observer,
                    handle,
                    &get_request,
                    out,
                    detail,
                )
            }
        })
    }

    fn token_declare(
        &mut self,
        session: &mut CEntity,
        request: &TmpReqTokenDeclarePayload<Heap>,
        _handle: u64,
    ) -> Result<CEntity, Failure> {
        let Some(declare) = self.functions.token_declare else {
            return Err(Failure::unsupported());
        };
        let keyexpr = c_text(request.keyexpr.as_str())?;
        let context = self.functions.context;
        Self::make(kind::TOKEN, |out, detail| {
            // SAFETY: the program's function; every pointer lives for the call.
            unsafe { declare(context, session.pointer, keyexpr.as_ptr(), out, detail) }
        })
    }

    fn token_undeclare(&mut self, token: CEntity) -> Result<(), Kept<CEntity>> {
        self.end(token, self.functions.token_undeclare)
    }
}

/// The bytes of a `wzut_bytes`; none when its data is NULL.
///
/// # Safety
///
/// A non-NULL `data` points at `len` readable bytes.
unsafe fn bytes_of<'a>(value: WzutBytes) -> Option<&'a [u8]> {
    if value.data.is_null() {
        return None;
    }
    // SAFETY: the caller's.
    Some(unsafe { std::slice::from_raw_parts(value.data, value.len) })
}

fn bounded_text<const N: usize>(value: &[u8]) -> Option<SceString<N, Heap>> {
    SceString::from_text(std::str::from_utf8(value).ok()?).ok()
}

fn bounded_bytes<const N: usize>(value: &[u8]) -> Option<SceBytes<N, Heap>> {
    SceBytes::from_slice(value).ok()
}

/// What a field the program gives makes: absent, the value, or nothing the protocol carries.
fn optional<T>(value: Option<&[u8]>, make: impl FnOnce(&[u8]) -> Option<T>) -> Option<Option<T>> {
    match value {
        None => Some(None),
        Some(value) => make(value).map(Some),
    }
}

/// # Safety
///
/// Every pointer of `sample` is the header's.
unsafe fn sample_of(subscriber: u64, sample: &WzutSample) -> Option<TmpIndSamplePayload<Heap>> {
    let sample_kind = match sample.sample_kind {
        0 => TmpIndSampleSampleKind::Put,
        1 => TmpIndSampleSampleKind::Delete,
        _ => return None,
    };
    // SAFETY: the caller's, for every field.
    unsafe {
        let stamped = optional(bytes_of(sample.timestamp_id), timestamp_id)?;
        Some(TmpIndSamplePayload {
            subscriber,
            sample_kind,
            keyexpr: bounded_text(bytes_of(sample.keyexpr)?)?,
            payload: bounded_bytes(bytes_of(sample.payload).unwrap_or_default())?,
            encoding: optional(bytes_of(sample.encoding), bounded_text)?,
            attachment: optional(bytes_of(sample.attachment), bounded_bytes)?,
            timestamp_time: stamped.is_some().then_some(sample.timestamp_time),
            timestamp_id: stamped,
            priority: match sample.priority {
                -1 => None,
                priority => Some(u64::try_from(priority).ok()?),
            },
        })
    }
}

/// The observer a `wzut_observer` pointer names; none when it is NULL.
///
/// # Safety
///
/// A non-NULL `observer` is one the library handed the program, alive for the call.
unsafe fn observer_of<'a>(observer: *mut WzutObserver) -> Option<&'a Observer<CEntity>> {
    // SAFETY: the caller's; the library hands out `Arc::as_ptr` of an `Observer<CEntity>`.
    unsafe { observer.cast::<Observer<CEntity>>().cast_const().as_ref() }
}

/// `wzut_observe_sample`: a subscriber received `sample`. A sample the protocol cannot carry (a
/// kind it has not, a key expression that is not text, a field past its bound) is counted lost.
///
/// # Safety
///
/// `observer` is one the library handed the program and `sample` the header's, alive for the
/// call.
#[no_mangle]
pub unsafe extern "C" fn wzut_observe_sample(
    observer: *mut WzutObserver,
    subscriber: u64,
    sample: *const WzutSample,
) {
    // SAFETY: the caller's.
    let Some(observer) = (unsafe { observer_of(observer) }) else {
        return;
    };
    // SAFETY: the caller's.
    match unsafe { sample.as_ref() }.and_then(|sample| unsafe { sample_of(subscriber, sample) }) {
        // A full queue counts it lost; a sample holds nothing to return.
        Some(sample) => {
            observer.observe(Observation::Sample(sample));
        }
        None => observer.lose(),
    }
}

/// `wzut_observe_query`: a queryable received a query, which the program keeps as `query`. False
/// when the library did not keep it (a selector or a payload the protocol cannot carry, or a full
/// queue), counted lost, and the program releases it.
///
/// # Safety
///
/// `observer` is one the library handed the program; `selector` and `payload` the header's,
/// alive for the call.
#[no_mangle]
pub unsafe extern "C" fn wzut_observe_query(
    observer: *mut WzutObserver,
    queryable: u64,
    query: *mut c_void,
    selector: WzutBytes,
    payload: WzutBytes,
) -> bool {
    // SAFETY: the caller's.
    let Some(observer) = (unsafe { observer_of(observer) }) else {
        return false;
    };
    // SAFETY: the caller's.
    let made = unsafe {
        bytes_of(selector)
            .and_then(bounded_text)
            .zip(optional(bytes_of(payload), bounded_bytes))
    };
    let (Some((selector, payload)), false) = (made, query.is_null()) else {
        observer.lose();
        return false;
    };
    let query = CEntity {
        kind: kind::QUERY,
        pointer: query,
    };
    observer.observe(Observation::Query {
        queryable,
        query,
        selector,
        payload,
    })
}

/// `wzut_observe_reply`: a get received a reply. One the protocol cannot carry is counted lost.
///
/// # Safety
///
/// `observer` is one the library handed the program; `keyexpr` and `payload` the header's,
/// alive for the call.
#[no_mangle]
pub unsafe extern "C" fn wzut_observe_reply(
    observer: *mut WzutObserver,
    get: u64,
    keyexpr: WzutBytes,
    payload: WzutBytes,
    is_error: bool,
) {
    // SAFETY: the caller's.
    let Some(observer) = (unsafe { observer_of(observer) }) else {
        return;
    };
    // SAFETY: the caller's.
    let made = unsafe {
        optional(bytes_of(keyexpr), bounded_text)
            .zip(bounded_bytes(bytes_of(payload).unwrap_or_default()))
    };
    match made {
        Some((keyexpr, payload)) => {
            observer.observe(Observation::Reply(TmpIndReplyPayload {
                get,
                keyexpr,
                payload,
                is_error,
            }));
        }
        None => observer.lose(),
    }
}

/// `wzut_observe_reply_end`: a get received its last reply.
///
/// # Safety
///
/// `observer` is one the library handed the program, alive for the call.
#[no_mangle]
pub unsafe extern "C" fn wzut_observe_reply_end(observer: *mut WzutObserver, get: u64) {
    // SAFETY: the caller's.
    if let Some(observer) = unsafe { observer_of(observer) } {
        observer.observe(Observation::ReplyEnd { get });
    }
}

/// The identity a program states, from its C texts.
///
/// # Safety
///
/// Each non-NULL pointer is a NUL-terminated text alive for the call.
pub unsafe fn identity_of(
    implementation: *const c_char,
    abi: *const c_char,
    statement_digest: *const c_char,
    statement_holds: bool,
) -> Identity {
    // SAFETY: the caller's.
    let read = |value: *const c_char| unsafe {
        (!value.is_null()).then(|| text(&CStr::from_ptr(value).to_string_lossy()))
    };
    Identity {
        implementation: read(implementation).unwrap_or_default(),
        abi: read(abi),
        statement_digest: read(statement_digest),
        pics: None,
        statement_holds,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_conformance_ut::executor::{Executor, Lower, Upper, TMP_VERSION};
    use wz_conformance_ut::tmp::tmp_lower_pdu::TmpLowerPdu;
    use wz_conformance_ut::tmp::tmp_msg_command::TmpMsgCommandPayload;
    use wz_conformance_ut::tmp::tmp_msg_confirm::TmpMsgConfirmPayload;
    use wz_conformance_ut::tmp::tmp_msg_hello::TmpMsgHelloPayload;
    use wz_conformance_ut::tmp::tmp_msg_reset::TmpMsgResetPayload;
    use wz_conformance_ut::tmp::tmp_req_session_close::TmpReqSessionClosePayload;
    use wz_conformance_ut::tmp::tmp_req_session_open_session_mode::TmpReqSessionOpenSessionMode;
    use wz_conformance_ut::tmp::tmp_req_session_zid::TmpReqSessionZidPayload;
    use wz_conformance_ut::tmp::tmp_req_timestamp_new::TmpReqTimestampNewPayload;
    use wz_conformance_ut::tmp::tmp_request::TmpRequest;
    use wz_conformance_ut::tmp::tmp_upper_pdu::TmpUpperPdu;

    #[derive(Default)]
    struct Record {
        calls: Vec<String>,
        released: Vec<(u8, usize)>,
        answer: c_int,
        takes: bool,
    }

    fn record<'a>(context: Ctx) -> &'a mut Record {
        // SAFETY: every test hands the functions a live `Record` as their context.
        unsafe { &mut *context.cast::<Record>() }
    }

    fn say(detail: Detail, said: &str) {
        // SAFETY: the library hands every function a detail to write.
        let detail = unsafe { &mut *detail };
        for (at, byte) in said.bytes().enumerate() {
            detail.text[at] = byte as c_char;
        }
    }

    fn entity_at(address: usize) -> *mut c_void {
        ptr::without_provenance_mut(address)
    }

    unsafe extern "C" fn open(
        context: Ctx,
        observer: *mut WzutObserver,
        handle: u64,
        request: *const WzutSessionOpen,
        out: Out,
        _detail: Detail,
    ) -> c_int {
        // SAFETY: the header's pointers, alive for the call.
        let (request, connect) = unsafe {
            let request = &*request;
            (
                request,
                CStr::from_ptr(request.connect_to)
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        let listen = if request.listen_on.is_null() {
            "-"
        } else {
            "?"
        };
        record(context).calls.push(format!(
            "open {} {handle} {connect} {listen} {} {}",
            request.mode,
            request.max_message_size,
            !observer.is_null()
        ));
        // SAFETY: the library's place for the entity.
        unsafe { *out = entity_at(0x1000 + handle as usize) };
        0
    }

    unsafe extern "C" fn open_nothing(
        _context: Ctx,
        _observer: *mut WzutObserver,
        _handle: u64,
        _request: *const WzutSessionOpen,
        _out: Out,
        _detail: Detail,
    ) -> c_int {
        0
    }

    unsafe extern "C" fn close(context: Ctx, session: Out, detail: Detail) -> c_int {
        // SAFETY: the library's place of the entity.
        let session = unsafe { &mut *session };
        record(context)
            .calls
            .push(format!("close {:#x}", session.addr()));
        if record(context).takes {
            *session = ptr::null_mut();
        }
        say(detail, "busy");
        record(context).answer
    }

    unsafe extern "C" fn zid(
        _context: Ctx,
        _session: *mut c_void,
        id: *mut u8,
        len: *mut usize,
        _detail: Detail,
    ) -> c_int {
        // SAFETY: 16 bytes to write and their count, the header's.
        unsafe {
            id.copy_from_nonoverlapping([1u8, 2, 3].as_ptr(), 3);
            *len = 3;
        }
        0
    }

    unsafe extern "C" fn release(context: Ctx, kind: u8, entity: *mut c_void) {
        record(context).released.push((kind, entity.addr()));
    }

    fn functions(context: *mut Record) -> WzutAdapter {
        WzutAdapter {
            context: context.cast(),
            session_open: Some(open),
            session_close: Some(close),
            session_zid: Some(zid),
            timestamp_new: None,
            keyexpr_declare: None,
            keyexpr_undeclare: None,
            publisher_declare: None,
            publisher_undeclare: None,
            publisher_put: None,
            publisher_delete: None,
            session_put: None,
            session_delete: None,
            subscriber_declare: None,
            subscriber_undeclare: None,
            queryable_declare: None,
            queryable_undeclare: None,
            query_reply: None,
            query_end: None,
            get: None,
            token_declare: None,
            token_undeclare: None,
            release: Some(release),
        }
    }

    fn identity() -> Identity {
        // SAFETY: NUL-terminated texts, or NULL.
        unsafe { identity_of(c"a build".as_ptr(), ptr::null(), ptr::null(), true) }
    }

    /// An executor over `functions`, a hello accepted.
    fn executor(functions: WzutAdapter) -> Executor<CAdapter> {
        let adapter =
            CAdapter::new(functions, identity(), Arc::new(Observer::new(4))).expect("an adapter");
        let mut executor = Executor::new(adapter);
        let hello = TmpLowerPdu::Hello(TmpMsgHelloPayload {
            tmp_version: TMP_VERSION,
            suite: text("zenoh"),
        });
        assert!(matches!(
            executor.receive(&hello),
            TmpUpperPdu::HelloReply(_)
        ));
        executor
    }

    fn command(number: u64, request: TmpRequest<Heap>) -> Lower {
        TmpLowerPdu::Command(TmpMsgCommandPayload {
            sequence_number: number,
            request,
        })
    }

    fn open_request() -> TmpRequest<Heap> {
        TmpRequest::SESSIONOPEN(TmpReqSessionOpenPayload {
            session_mode: TmpReqSessionOpenSessionMode::Peer,
            connect_to: Some(text("tcp/127.0.0.1:7447")),
            listen_on: None,
            max_message_size: None,
        })
    }

    fn confirm(upper: Upper) -> TmpMsgConfirmPayload<Heap> {
        match upper {
            TmpUpperPdu::Confirm(confirm) => confirm,
            other => panic!("not a confirm: {other:?}"),
        }
    }

    fn detail(confirm: &TmpMsgConfirmPayload<Heap>) -> &str {
        confirm.detail.as_ref().map_or("", |detail| detail.as_str())
    }

    #[test]
    fn a_program_without_release_is_refused() {
        let mut functions = functions(ptr::null_mut());
        functions.release = None;
        let refused = CAdapter::new(functions, identity(), Arc::new(Observer::new(1)));
        assert!(matches!(refused, Err(Refused::NoRelease)));
    }

    #[test]
    fn a_made_entity_is_the_programs_pointer_released_by_its_kind() {
        let context = Box::into_raw(Box::<Record>::default());
        let mut executor = executor(functions(context));
        let opened = confirm(executor.receive(&command(1, open_request())));
        assert_eq!((opened.result, opened.handle), (TmpResult::Ok, Some(1)));
        let reset = TmpLowerPdu::Reset(TmpMsgResetPayload { sequence_number: 2 });
        assert_eq!(confirm(executor.receive(&reset)).result, TmpResult::Ok);
        drop(executor);
        // SAFETY: made by `Box::into_raw` above, and no function is called after.
        let record = unsafe { Box::from_raw(context) };
        assert_eq!(record.calls, ["open 1 1 tcp/127.0.0.1:7447 - -1 true"]);
        assert_eq!(record.released, [(kind::SESSION, 0x1001)]);
    }

    #[test]
    fn the_largest_message_is_the_programs_and_one_past_the_header_never_reaches_it() {
        let context = Box::into_raw(Box::<Record>::default());
        let mut executor = executor(functions(context));
        let mut open_with = |number, most| {
            let TmpRequest::SESSIONOPEN(mut asked) = open_request() else {
                unreachable!("an open");
            };
            asked.max_message_size = Some(most);
            confirm(executor.receive(&command(number, TmpRequest::SESSIONOPEN(asked))))
        };
        assert_eq!(open_with(1, 2000).result, TmpResult::Ok);
        let refused = open_with(2, u64::MAX);
        assert_eq!(
            (refused.result, detail(&refused)),
            (TmpResult::InvalidArgument, "max-message-size: past i64")
        );
        drop(executor);
        // SAFETY: made by `Box::into_raw` above, and no function is called after.
        let record = unsafe { Box::from_raw(context) };
        assert_eq!(record.calls, ["open 1 1 tcp/127.0.0.1:7447 - 2000 true"]);
    }

    #[test]
    fn an_answer_and_what_the_program_said_are_the_confirms() {
        let context = Box::into_raw(Box::new(Record {
            answer: 5,
            ..Record::default()
        }));
        let mut executor = executor(functions(context));
        confirm(executor.receive(&command(1, open_request())));
        let close = TmpRequest::SESSIONCLOSE(TmpReqSessionClosePayload { session: 1 });
        let failed = confirm(executor.receive(&command(2, close.clone())));
        assert_eq!(
            (failed.result, detail(&failed)),
            (TmpResult::Failed, "busy")
        );
        // The program left the session in its place: it is there still.
        let zid = TmpRequest::SESSIONZID(TmpReqSessionZidPayload { session: 1 });
        let answered = confirm(executor.receive(&command(3, zid)));
        assert_eq!(answered.result, TmpResult::Ok);
        assert_eq!(
            answered.answer.as_ref().map(|id| id.as_slice()),
            Some(&[1u8, 2, 3][..])
        );
        // SAFETY: no function runs while the record is read.
        unsafe { (*context).answer = 77 };
        let unknown = confirm(executor.receive(&command(4, close)));
        assert_eq!(unknown.result, TmpResult::Failed);
        assert_eq!(
            detail(&unknown),
            "the adapter answered 77, no result of the protocol: busy"
        );
        drop(executor);
        // SAFETY: made by `Box::into_raw` above, and no function is called after.
        drop(unsafe { Box::from_raw(context) });
    }

    #[test]
    fn a_failed_ending_that_wrote_null_leaves_no_entity() {
        let context = Box::into_raw(Box::new(Record {
            answer: 5,
            takes: true,
            ..Record::default()
        }));
        let mut executor = executor(functions(context));
        confirm(executor.receive(&command(1, open_request())));
        let close = TmpRequest::SESSIONCLOSE(TmpReqSessionClosePayload { session: 1 });
        let failed = confirm(executor.receive(&command(2, close.clone())));
        assert_eq!(
            (failed.result, detail(&failed)),
            (TmpResult::Failed, "busy")
        );
        let again = confirm(executor.receive(&command(3, close)));
        assert_eq!(again.result, TmpResult::UnknownHandle);
        executor.close();
        drop(executor);
        // SAFETY: made by `Box::into_raw` above, and no function is called after.
        let record = unsafe { Box::from_raw(context) };
        assert!(record.released.is_empty());
    }

    #[test]
    fn a_function_the_program_has_not_is_unsupported() {
        let context = Box::into_raw(Box::<Record>::default());
        let mut functions = functions(context);
        functions.session_close = None;
        let mut executor = executor(functions);
        confirm(executor.receive(&command(1, open_request())));
        let close = TmpRequest::SESSIONCLOSE(TmpReqSessionClosePayload { session: 1 });
        let refused = confirm(executor.receive(&command(2, close)));
        assert_eq!(refused.result, TmpResult::Unsupported);
        // The session is still the executor's: a reset takes it back.
        let reset = TmpLowerPdu::Reset(TmpMsgResetPayload { sequence_number: 3 });
        assert_eq!(confirm(executor.receive(&reset)).result, TmpResult::Ok);
        drop(executor);
        // SAFETY: made by `Box::into_raw` above, and no function is called after.
        let record = unsafe { Box::from_raw(context) };
        assert_eq!(record.released, [(kind::SESSION, 0x1001)]);
    }

    #[test]
    fn an_ok_that_made_no_entity_is_a_failure() {
        let mut functions = functions(Box::into_raw(Box::<Record>::default()));
        functions.session_open = Some(open_nothing);
        let context = functions.context;
        let mut executor = executor(functions);
        let failed = confirm(executor.receive(&command(1, open_request())));
        assert_eq!(failed.result, TmpResult::Failed);
        assert_eq!(failed.handle, None);
        drop(executor);
        // SAFETY: made by `Box::into_raw` above, and no function is called after.
        drop(unsafe { Box::from_raw(context.cast::<Record>()) });
    }

    unsafe extern "C" fn stamp(
        context: Ctx,
        _session: *mut c_void,
        time: *mut u64,
        id: *mut u8,
        len: *mut usize,
        _detail: Detail,
    ) -> c_int {
        // SAFETY: a time, 16 bytes and their count to write, the header's.
        unsafe {
            *time = 7;
            id.copy_from_nonoverlapping([4u8, 5].as_ptr(), 2);
            *len = if record(context).takes { 17 } else { 2 };
        }
        0
    }

    #[test]
    fn a_made_timestamp_is_the_confirms_and_an_id_past_16_bytes_is_a_failure() {
        let context = Box::into_raw(Box::<Record>::default());
        let mut functions = functions(context);
        functions.timestamp_new = Some(stamp);
        let mut executor = executor(functions);
        confirm(executor.receive(&command(1, open_request())));
        let make = TmpRequest::TIMESTAMPNEW(TmpReqTimestampNewPayload { session: 1 });
        let made = confirm(executor.receive(&command(2, make.clone())));
        let id = made.timestamp_id.as_ref().map(|id| id.as_slice());
        assert_eq!(
            (made.result, made.timestamp_time, id),
            (TmpResult::Ok, Some(7), Some(&[4u8, 5][..]))
        );
        // SAFETY: no function runs while the record is written.
        unsafe { (*context).takes = true };
        let past = confirm(executor.receive(&command(3, make)));
        assert_eq!(
            (past.result, past.timestamp_time, detail(&past)),
            (
                TmpResult::Failed,
                None,
                "the adapter wrote a zenoh id past 16 bytes"
            )
        );
        drop(executor);
        // SAFETY: made by `Box::into_raw` above, and no function is called after.
        drop(unsafe { Box::from_raw(context) });
    }

    fn bytes(value: &[u8]) -> WzutBytes {
        WzutBytes {
            data: value.as_ptr(),
            len: value.len(),
        }
    }

    const ABSENT: WzutBytes = WzutBytes {
        data: ptr::null(),
        len: 0,
    };

    fn pointer(observer: &Arc<Observer<CEntity>>) -> *mut WzutObserver {
        Arc::as_ptr(observer).cast_mut().cast()
    }

    #[test]
    fn a_sample_is_queued_with_every_field_it_has() {
        let observer = Arc::new(Observer::new(4));
        let sample = WzutSample {
            sample_kind: 1,
            keyexpr: bytes(b"a/b"),
            payload: bytes(b"xy"),
            encoding: bytes(b"text/plain"),
            attachment: ABSENT,
            timestamp_time: 7,
            timestamp_id: bytes(&[1, 0, 2, 0, 0]),
            priority: 5,
        };
        // SAFETY: the observer and the sample live for the call.
        unsafe { wzut_observe_sample(pointer(&observer), 9, &sample) };
        let drained = observer.drain();
        let [(_, Observation::Sample(seen))] = drained.observations.as_slice() else {
            panic!("not one sample: {:?}", drained.observations);
        };
        assert_eq!(seen.subscriber, 9);
        assert_eq!(seen.sample_kind, TmpIndSampleSampleKind::Delete);
        assert_eq!(seen.keyexpr.as_str(), "a/b");
        assert_eq!(seen.payload.as_slice(), b"xy");
        assert_eq!(
            seen.encoding.as_ref().map(|e| e.as_str()),
            Some("text/plain")
        );
        assert!(seen.attachment.is_none());
        // The zeros at the id's end are the width of the API's id and none of the node's.
        let id = seen.timestamp_id.as_ref().map(|id| id.as_slice());
        assert_eq!((seen.timestamp_time, id), (Some(7), Some(&[1, 0, 2][..])));
        assert_eq!(seen.priority, Some(5));
        assert_eq!(drained.lost, 0);
    }

    #[test]
    fn a_sample_the_protocol_cannot_carry_is_counted_lost() {
        let observer = Arc::new(Observer::new(4));
        let not_text = WzutSample {
            sample_kind: 0,
            keyexpr: bytes(&[0xff]),
            payload: ABSENT,
            encoding: ABSENT,
            attachment: ABSENT,
            timestamp_time: 7,
            timestamp_id: ABSENT,
            priority: -1,
        };
        let no_kind = WzutSample {
            sample_kind: 9,
            keyexpr: bytes(b"a"),
            ..not_text
        };
        let past = vec![0u8; 4097];
        let too_long = WzutSample {
            keyexpr: bytes(b"a"),
            payload: bytes(&past),
            ..not_text
        };
        let of_no_node = WzutSample {
            keyexpr: bytes(b"a"),
            timestamp_id: bytes(&[0; 16]),
            ..not_text
        };
        for sample in [&not_text, &no_kind, &too_long, &of_no_node] {
            // SAFETY: the observer and the sample live for the call.
            unsafe { wzut_observe_sample(pointer(&observer), 1, sample) };
        }
        // SAFETY: a NULL sample is reported lost, and a NULL observer is no call at all.
        unsafe {
            wzut_observe_sample(pointer(&observer), 1, ptr::null());
            wzut_observe_sample(ptr::null_mut(), 1, &no_kind);
        }
        let drained = observer.drain();
        assert!(drained.observations.is_empty());
        assert_eq!(drained.lost, 5);
    }

    #[test]
    fn a_query_not_kept_is_the_programs_to_release() {
        let observer = Arc::new(Observer::new(1));
        let query = entity_at(0x2000);
        // SAFETY: the observer and the bytes live for each call.
        let kept = unsafe {
            [
                wzut_observe_query(pointer(&observer), 4, query, bytes(b"a/b?x=1"), ABSENT),
                wzut_observe_query(pointer(&observer), 4, query, bytes(b"a/b"), ABSENT),
                wzut_observe_query(pointer(&observer), 4, query, ABSENT, ABSENT),
                wzut_observe_query(pointer(&observer), 4, ptr::null_mut(), bytes(b"a"), ABSENT),
            ]
        };
        assert_eq!(kept, [true, false, false, false]);
        let drained = observer.drain();
        assert_eq!(drained.lost, 3);
        let [(
            _,
            Observation::Query {
                queryable,
                query,
                selector,
                payload,
            },
        )] = drained.observations.as_slice()
        else {
            panic!("not one query: {:?}", drained.observations);
        };
        assert_eq!(
            (*queryable, query.kind(), query.pointer().addr()),
            (4, kind::QUERY, 0x2000)
        );
        assert_eq!((selector.as_str(), payload.is_none()), ("a/b?x=1", true));
    }

    #[test]
    fn a_reply_and_its_end_are_queued() {
        let observer = Arc::new(Observer::new(4));
        // SAFETY: the observer and the bytes live for each call.
        unsafe {
            wzut_observe_reply(pointer(&observer), 6, ABSENT, bytes(b"v"), true);
            wzut_observe_reply_end(pointer(&observer), 6);
        }
        let drained = observer.drain();
        let [(_, Observation::Reply(reply)), (_, Observation::ReplyEnd { get: 6 })] =
            drained.observations.as_slice()
        else {
            panic!("not a reply and its end: {:?}", drained.observations);
        };
        assert_eq!(
            (reply.get, reply.keyexpr.is_none(), reply.is_error),
            (6, true, true)
        );
        assert_eq!(reply.payload.as_slice(), b"v");
    }
}
