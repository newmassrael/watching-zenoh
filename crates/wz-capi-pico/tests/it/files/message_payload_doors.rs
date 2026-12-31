// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The payload of a catalog message through the `zext_payload_schema_*` and
//! `zext_message_payload_*` doors, driven as a C program drives them: a schema read from the
//! descriptor set `protoc` compiled the program's `.proto` file into (and, with `proto-text`,
//! from the file's text), a payload made for a message of the catalog, values set at paths, the
//! bytes encoded into the program's buffer, decoded into another payload and read back.
//!
//! What the payload does with a path, a value and the bytes is the model tests' of `wz-app-frame`'s
//! `message_payload`. What those cannot show is the part a C program relies on: that each refusal
//! is its own code and leaves a sentence, that a buffer too small is told with the size it needs,
//! that a refused making leaves the gravestone, and that a payload holds its schema past the
//! schema's own drop. The catalog is the reader's synthetic one, and the schema and every value are
//! synthetic; every expected byte is laid by hand.

#![cfg(feature = "message-payload")]

use std::ffi::{c_void, CStr, CString};
use std::ops::{Deref, DerefMut};

use crate::short_storage::lies_in_what_it_was_told;
use wz_app_frame::message_payload::Refusal;
use wz_capi_pico::message_catalog::*;
use wz_capi_pico::message_payload::*;
#[cfg(feature = "proto-text")]
use wz_capi_pico::proto_file::zext_proto_file_t;
use wz_capi_pico::result::{
    ZResult, ZEXT_ERR_PAYLOAD_ABSENT, ZEXT_ERR_PAYLOAD_PATH, ZEXT_ERR_PAYLOAD_RANGE,
    ZEXT_ERR_PAYLOAD_TYPE, ZEXT_ERR_PAYLOAD_WIRE, Z_EINVAL, Z_ERR_CONFIG_INVALID_VALUE, Z_ERR_NULL,
    Z_ERR_OVERFLOW, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK,
};
use wz_capi_pico::{
    z_internal_string_check, z_owned_string_t, z_string_data, z_string_drop, z_string_len,
    z_string_loan, z_string_move,
};
use wz_host_test_support::program_storage::ProgramStorage;

/// What a call refused for `why` tells: the rule, by the sentence it has of its own, with the path
/// and the values of the call left out.
fn rule(why: Refusal) -> &'static str {
    why.sentence().to_str().expect("a sentence is UTF-8")
}

const CATALOG: &str = include_str!("../../../../wz-app-frame/catalog/synthetic.json5");
/// The synthetic catalog's first message and its key.
const POSE: usize = 0;
const POSE_KEY: &str = "demo/catalog/pose";

/// The schema of these tests, as the program writes it in `syn/door.proto`.
#[cfg(feature = "proto-text")]
const SCHEMA: &str = r#"
syntax = "proto3";
package syn.door;

enum Tone {
  TONE_NONE = 0;
  TONE_WARM = 1;
  TONE_COLD = 2;
}

message Point {
  sint32 x = 1;
  sint32 y = 2;
}

message Pose {
  uint32 serial = 1;
  int32 offset = 2;
  double weight = 3;
  bool lit = 4;
  string label = 5;
  bytes blob = 6;
  Tone tone = 7;
  Point origin = 8;
  repeated Point path = 9;
  optional uint64 stamp = 10;
}
"#;

/// `SCHEMA` as `protoc --include_imports -o` compiles it from `syn/door.proto`: the
/// `FileDescriptorSet` a program builds into itself.
const SCHEMA_SET: &[u8] = &[
    0x0a, 0xa0, 0x03, 0x0a, 0x0e, 0x73, 0x79, 0x6e, 0x2f, 0x64, 0x6f, 0x6f, 0x72, 0x2e, 0x70, 0x72,
    0x6f, 0x74, 0x6f, 0x12, 0x08, 0x73, 0x79, 0x6e, 0x2e, 0x64, 0x6f, 0x6f, 0x72, 0x22, 0x23, 0x0a,
    0x05, 0x50, 0x6f, 0x69, 0x6e, 0x74, 0x12, 0x0c, 0x0a, 0x01, 0x78, 0x18, 0x01, 0x20, 0x01, 0x28,
    0x11, 0x52, 0x01, 0x78, 0x12, 0x0c, 0x0a, 0x01, 0x79, 0x18, 0x02, 0x20, 0x01, 0x28, 0x11, 0x52,
    0x01, 0x79, 0x22, 0xa1, 0x02, 0x0a, 0x04, 0x50, 0x6f, 0x73, 0x65, 0x12, 0x16, 0x0a, 0x06, 0x73,
    0x65, 0x72, 0x69, 0x61, 0x6c, 0x18, 0x01, 0x20, 0x01, 0x28, 0x0d, 0x52, 0x06, 0x73, 0x65, 0x72,
    0x69, 0x61, 0x6c, 0x12, 0x16, 0x0a, 0x06, 0x6f, 0x66, 0x66, 0x73, 0x65, 0x74, 0x18, 0x02, 0x20,
    0x01, 0x28, 0x05, 0x52, 0x06, 0x6f, 0x66, 0x66, 0x73, 0x65, 0x74, 0x12, 0x16, 0x0a, 0x06, 0x77,
    0x65, 0x69, 0x67, 0x68, 0x74, 0x18, 0x03, 0x20, 0x01, 0x28, 0x01, 0x52, 0x06, 0x77, 0x65, 0x69,
    0x67, 0x68, 0x74, 0x12, 0x10, 0x0a, 0x03, 0x6c, 0x69, 0x74, 0x18, 0x04, 0x20, 0x01, 0x28, 0x08,
    0x52, 0x03, 0x6c, 0x69, 0x74, 0x12, 0x14, 0x0a, 0x05, 0x6c, 0x61, 0x62, 0x65, 0x6c, 0x18, 0x05,
    0x20, 0x01, 0x28, 0x09, 0x52, 0x05, 0x6c, 0x61, 0x62, 0x65, 0x6c, 0x12, 0x12, 0x0a, 0x04, 0x62,
    0x6c, 0x6f, 0x62, 0x18, 0x06, 0x20, 0x01, 0x28, 0x0c, 0x52, 0x04, 0x62, 0x6c, 0x6f, 0x62, 0x12,
    0x22, 0x0a, 0x04, 0x74, 0x6f, 0x6e, 0x65, 0x18, 0x07, 0x20, 0x01, 0x28, 0x0e, 0x32, 0x0e, 0x2e,
    0x73, 0x79, 0x6e, 0x2e, 0x64, 0x6f, 0x6f, 0x72, 0x2e, 0x54, 0x6f, 0x6e, 0x65, 0x52, 0x04, 0x74,
    0x6f, 0x6e, 0x65, 0x12, 0x27, 0x0a, 0x06, 0x6f, 0x72, 0x69, 0x67, 0x69, 0x6e, 0x18, 0x08, 0x20,
    0x01, 0x28, 0x0b, 0x32, 0x0f, 0x2e, 0x73, 0x79, 0x6e, 0x2e, 0x64, 0x6f, 0x6f, 0x72, 0x2e, 0x50,
    0x6f, 0x69, 0x6e, 0x74, 0x52, 0x06, 0x6f, 0x72, 0x69, 0x67, 0x69, 0x6e, 0x12, 0x23, 0x0a, 0x04,
    0x70, 0x61, 0x74, 0x68, 0x18, 0x09, 0x20, 0x03, 0x28, 0x0b, 0x32, 0x0f, 0x2e, 0x73, 0x79, 0x6e,
    0x2e, 0x64, 0x6f, 0x6f, 0x72, 0x2e, 0x50, 0x6f, 0x69, 0x6e, 0x74, 0x52, 0x04, 0x70, 0x61, 0x74,
    0x68, 0x12, 0x19, 0x0a, 0x05, 0x73, 0x74, 0x61, 0x6d, 0x70, 0x18, 0x0a, 0x20, 0x01, 0x28, 0x04,
    0x48, 0x00, 0x52, 0x05, 0x73, 0x74, 0x61, 0x6d, 0x70, 0x88, 0x01, 0x01, 0x42, 0x08, 0x0a, 0x06,
    0x5f, 0x73, 0x74, 0x61, 0x6d, 0x70, 0x2a, 0x33, 0x0a, 0x04, 0x54, 0x6f, 0x6e, 0x65, 0x12, 0x0d,
    0x0a, 0x09, 0x54, 0x4f, 0x4e, 0x45, 0x5f, 0x4e, 0x4f, 0x4e, 0x45, 0x10, 0x00, 0x12, 0x0d, 0x0a,
    0x09, 0x54, 0x4f, 0x4e, 0x45, 0x5f, 0x57, 0x41, 0x52, 0x4d, 0x10, 0x01, 0x12, 0x0d, 0x0a, 0x09,
    0x54, 0x4f, 0x4e, 0x45, 0x5f, 0x43, 0x4f, 0x4c, 0x44, 0x10, 0x02, 0x62, 0x06, 0x70, 0x72, 0x6f,
    0x74, 0x6f, 0x33,
];

type Owned = zext_owned_message_payload_t;

/// The values and the bytes a payload of these tests holds at once: room for every test's.
const FIELDS: usize = 32;
const BYTES: usize = 256;

/// A payload and the program's storage it keeps its values in, which outlives it.
#[derive(Debug)]
struct Made {
    payload: Owned,
    _storage: ProgramStorage,
}

impl Deref for Made {
    type Target = Owned;

    fn deref(&self) -> &Owned {
        &self.payload
    }
}

impl DerefMut for Made {
    fn deref_mut(&mut self) -> &mut Owned {
        &mut self.payload
    }
}

/// The text of a string slot a door wrote, which is then dropped; empty for the null state.
unsafe fn take(out: &mut z_owned_string_t) -> String {
    if !z_internal_string_check(out) {
        return String::new();
    }
    let loaned = z_string_loan(out);
    let len = z_string_len(loaned);
    let text = if len == 0 {
        String::new()
    } else {
        let bytes = std::slice::from_raw_parts(z_string_data(loaned).cast::<u8>(), len);
        String::from_utf8_lossy(bytes).into_owned()
    };
    z_string_drop(z_string_move(out));
    text
}

fn text(value: &str) -> CString {
    CString::new(value).expect("no NUL")
}

fn catalog() -> zext_owned_message_catalog_t {
    let body = text(CATALOG);
    unsafe {
        let mut this: zext_owned_message_catalog_t = std::mem::zeroed();
        let mut refusal: z_owned_string_t = std::mem::zeroed();
        let rc = zext_message_catalog_new(&mut this, body.as_ptr(), &mut refusal);
        let why = take(&mut refusal);
        assert_eq!(rc, Z_OK, "the synthetic catalog reads: {why}");
        this
    }
}

/// A schema of the descriptor set `set`, or the code and the reason it was refused with.
fn schema(set: &[u8]) -> Result<zext_owned_payload_schema_t, (ZResult, String)> {
    unsafe {
        let mut this: zext_owned_payload_schema_t = std::mem::zeroed();
        let mut refusal: z_owned_string_t = std::mem::zeroed();
        let rc = zext_payload_schema_from_descriptor_set(
            &mut this,
            set.as_ptr(),
            set.len(),
            &mut refusal,
        );
        made_schema(this, rc, &mut refusal)
    }
}

/// A schema of the one file `body` read as text, or the code and the reason it was refused with.
#[cfg(feature = "proto-text")]
fn schema_text(body: &[u8]) -> Result<zext_owned_payload_schema_t, (ZResult, String)> {
    let name = text("syn/door.proto");
    let mut file = body.to_vec();
    file.push(0);
    let files = [zext_proto_file_t {
        name: name.as_ptr(),
        text: file.as_ptr().cast(),
    }];
    unsafe {
        let mut this: zext_owned_payload_schema_t = std::mem::zeroed();
        let mut refusal: z_owned_string_t = std::mem::zeroed();
        let rc = zext_payload_schema_new(&mut this, files.as_ptr(), files.len(), &mut refusal);
        made_schema(this, rc, &mut refusal)
    }
}

/// The schema a door wrote with `rc`, held to the door's contract: a schema and no refusal, or
/// the gravestone and the code with its reason.
unsafe fn made_schema(
    this: zext_owned_payload_schema_t,
    rc: ZResult,
    refusal: &mut z_owned_string_t,
) -> Result<zext_owned_payload_schema_t, (ZResult, String)> {
    let why = take(refusal);
    if rc == Z_OK {
        assert!(why.is_empty(), "a schema read leaves no refusal: {why}");
        assert!(zext_internal_payload_schema_check(&this));
        Ok(this)
    } else {
        assert!(
            !zext_internal_payload_schema_check(&this),
            "a refused schema leaves the null state"
        );
        Err((rc, why))
    }
}

/// A payload of catalog message `index`, of message type `message`, or the code and the reason.
fn payload(
    catalog: &zext_owned_message_catalog_t,
    index: usize,
    schema: &zext_owned_payload_schema_t,
    message: &str,
) -> Result<Made, (ZResult, String)> {
    payload_holding(catalog, index, schema, message, FIELDS, BYTES)
}

/// [`payload`] in storage of `fields` values and `bytes` bytes, sized by the library.
fn payload_holding(
    catalog: &zext_owned_message_catalog_t,
    index: usize,
    schema: &zext_owned_payload_schema_t,
    message: &str,
    fields: usize,
    bytes: usize,
) -> Result<Made, (ZResult, String)> {
    let storage = ProgramStorage::holding(storage_size(fields, bytes).expect("a storage size"), 1);
    let options = zext_message_payload_options_t {
        struct_size: core::mem::size_of::<zext_message_payload_options_t>(),
        fields,
        bytes,
    };
    let lent = (storage.at(), storage.bytes());
    made_with(lent, catalog, index, schema, message, &options).map(|payload| Made {
        payload,
        _storage: storage,
    })
}

/// The payload `zext_message_payload_new_in` makes in the storage `lent` under `options`, or the code
/// and the reason.
fn made_with(
    lent: (*mut c_void, usize),
    catalog: &zext_owned_message_catalog_t,
    index: usize,
    schema: &zext_owned_payload_schema_t,
    message: &str,
    options: *const zext_message_payload_options_t,
) -> Result<Owned, (ZResult, String)> {
    let message = text(message);
    unsafe {
        let mut this: Owned = std::mem::zeroed();
        let mut refusal: z_owned_string_t = std::mem::zeroed();
        let rc = zext_message_payload_new_in(
            &mut this,
            lent.0,
            lent.1,
            zext_message_catalog_loan(catalog),
            index,
            zext_payload_schema_loan(schema),
            message.as_ptr(),
            options,
            &mut refusal,
        );
        let why = take(&mut refusal);
        if rc == Z_OK {
            assert!(zext_internal_message_payload_check(&this));
            Ok(this)
        } else {
            assert!(
                !zext_internal_message_payload_check(&this),
                "a refused payload leaves the null state"
            );
            Err((rc, why))
        }
    }
}

fn loan(p: &Owned) -> *const zext_loaned_message_payload_t {
    unsafe { zext_message_payload_loan(p) }
}

fn loan_mut(p: &mut Owned) -> *mut zext_loaned_message_payload_t {
    unsafe { zext_message_payload_loan_mut(p) }
}

fn set_int(p: &mut Owned, at: &str, value: i64) -> ZResult {
    let at = text(at);
    unsafe { zext_message_payload_set_int(loan_mut(p), at.as_ptr(), value, std::ptr::null_mut()) }
}

fn set_uint(p: &mut Owned, at: &str, value: u64) -> ZResult {
    let at = text(at);
    unsafe { zext_message_payload_set_uint(loan_mut(p), at.as_ptr(), value, std::ptr::null_mut()) }
}

fn set_double(p: &mut Owned, at: &str, value: f64) -> ZResult {
    let at = text(at);
    unsafe {
        zext_message_payload_set_double(loan_mut(p), at.as_ptr(), value, std::ptr::null_mut())
    }
}

fn set_bool(p: &mut Owned, at: &str, value: bool) -> ZResult {
    let at = text(at);
    unsafe { zext_message_payload_set_bool(loan_mut(p), at.as_ptr(), value, std::ptr::null_mut()) }
}

fn set_string(p: &mut Owned, at: &str, value: &str) -> ZResult {
    let at = text(at);
    let value = text(value);
    unsafe {
        zext_message_payload_set_string(
            loan_mut(p),
            at.as_ptr(),
            value.as_ptr(),
            std::ptr::null_mut(),
        )
    }
}

fn set_bytes(p: &mut Owned, at: &str, value: &[u8]) -> ZResult {
    let at = text(at);
    unsafe {
        zext_message_payload_set_bytes(
            loan_mut(p),
            at.as_ptr(),
            value.as_ptr(),
            value.len(),
            std::ptr::null_mut(),
        )
    }
}

fn get_int(p: &Owned, at: &str) -> Result<i64, ZResult> {
    let at = text(at);
    let mut out = 0i64;
    match unsafe {
        zext_message_payload_get_int(loan(p), at.as_ptr(), &mut out, std::ptr::null_mut())
    } {
        Z_OK => Ok(out),
        rc => Err(rc),
    }
}

fn get_uint(p: &Owned, at: &str) -> Result<u64, ZResult> {
    let at = text(at);
    let mut out = 0u64;
    match unsafe {
        zext_message_payload_get_uint(loan(p), at.as_ptr(), &mut out, std::ptr::null_mut())
    } {
        Z_OK => Ok(out),
        rc => Err(rc),
    }
}

fn count(p: &Owned, at: &str) -> Result<usize, ZResult> {
    let at = text(at);
    let mut out = 0usize;
    match unsafe {
        zext_message_payload_get_count(loan(p), at.as_ptr(), &mut out, std::ptr::null_mut())
    } {
        Z_OK => Ok(out),
        rc => Err(rc),
    }
}

/// The code a door answers, and the sentence it wrote to the refusal it was given; empty when it
/// wrote none.
fn said(call: impl FnOnce(*mut z_owned_string_t) -> ZResult) -> (ZResult, String) {
    unsafe {
        let mut out: z_owned_string_t = std::mem::zeroed();
        let rc = call(&mut out);
        (rc, take(&mut out))
    }
}

/// The bytes `p` encodes to, asked for by size first.
fn encoded(p: &Owned) -> Vec<u8> {
    unsafe {
        let mut size = 0usize;
        let (rc, why) = said(|refusal| {
            zext_message_payload_encode(loan(p), std::ptr::null_mut(), 0, &mut size, refusal)
        });
        if size == 0 {
            assert_eq!(rc, Z_OK, "an empty payload encodes into no room");
            assert_eq!(why, "", "a call not refused writes no sentence");
            return Vec::new();
        }
        assert_eq!(rc, Z_ERR_OVERFLOW, "no room is too little: {why}");
        assert!(!why.is_empty(), "a buffer too short leaves a sentence");
        let mut out = vec![0u8; size];
        let mut written = 0usize;
        assert_eq!(
            zext_message_payload_encode(
                loan(p),
                out.as_mut_ptr(),
                out.len(),
                &mut written,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(written, size);
        out
    }
}

fn drop_payload(p: &mut Owned) {
    unsafe {
        zext_message_payload_drop(zext_message_payload_move(p));
        assert!(!zext_internal_message_payload_check(p));
        zext_message_payload_drop(zext_message_payload_move(p));
    }
}

fn drop_schema(s: &mut zext_owned_payload_schema_t) {
    unsafe {
        zext_payload_schema_drop(zext_payload_schema_move(s));
        assert!(!zext_internal_payload_schema_check(s));
        zext_payload_schema_drop(zext_payload_schema_move(s));
    }
}

fn drop_catalog(c: &mut zext_owned_message_catalog_t) {
    unsafe { zext_message_catalog_drop(zext_message_catalog_move(c)) }
}

#[test]
fn a_payload_of_a_catalog_message_keeps_its_key_and_its_schema() {
    let _program = crate::programs::admit();
    let mut c = catalog();
    let mut s = schema(SCHEMA_SET).expect("the schema reads");
    let mut p = payload(&c, POSE, &s, "syn.door.Pose").expect("the payload is made");
    unsafe {
        let key = zext_message_payload_get_key_expr(loan(&p));
        assert!(!key.is_null());
        assert_eq!(CStr::from_ptr(key).to_str(), Ok(POSE_KEY));
    }
    // The schema and the catalog may go first: the payload holds what it needs of both.
    drop_schema(&mut s);
    drop_catalog(&mut c);
    assert_eq!(set_uint(&mut p, "serial", 150), Z_OK);
    assert_eq!(encoded(&p), [0x08, 0x96, 0x01]);
    drop_payload(&mut p);
    unsafe {
        assert!(zext_message_payload_get_key_expr(loan(&p)).is_null());
    }
}

#[test]
fn a_schema_or_a_payload_that_cannot_be_made_is_refused_by_code() {
    let _program = crate::programs::admit();
    let (rc, why) = schema(&[0xFF, 0xFE]).expect_err("refused");
    assert_eq!(
        rc, Z_ERR_CONFIG_INVALID_VALUE,
        "bytes that are no descriptor set"
    );
    assert!(!why.is_empty(), "the refusal says why");
    let (rc, _) = schema(&SCHEMA_SET[..SCHEMA_SET.len() - 1]).expect_err("refused");
    assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE, "a descriptor set cut short");
    unsafe {
        let mut this: zext_owned_payload_schema_t = std::mem::zeroed();
        assert_eq!(
            zext_payload_schema_from_descriptor_set(
                &mut this,
                std::ptr::null(),
                1,
                std::ptr::null_mut()
            ),
            Z_ERR_NULL,
            "null bytes with a length"
        );
        assert!(!zext_internal_payload_schema_check(&this));
        assert_eq!(
            zext_payload_schema_from_descriptor_set(
                std::ptr::null_mut(),
                SCHEMA_SET.as_ptr(),
                SCHEMA_SET.len(),
                std::ptr::null_mut()
            ),
            Z_ERR_NULL,
            "no slot for the schema"
        );
    }

    let mut c = catalog();
    let mut s = schema(SCHEMA_SET).expect("the schema reads");
    let (rc, _) = payload(&c, 9, &s, "syn.door.Pose").expect_err("refused");
    assert_eq!(rc, Z_EINVAL, "a message the catalog has not");
    let (rc, why) = payload(&c, POSE, &s, "syn.door.Nope").expect_err("refused");
    assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
    assert!(!why.is_empty(), "a type the schema has not leaves a reason");
    let (rc, _) = payload(&c, POSE, &s, "syn.door.Tone").expect_err("refused");
    assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE, "an enum is no message");
    let name = text("syn.door.Pose");
    unsafe {
        let mut this: Owned = std::mem::zeroed();
        assert_eq!(
            zext_message_payload_new_in(
                &mut this,
                std::ptr::null_mut(),
                0,
                zext_message_catalog_loan(&c),
                POSE,
                std::ptr::null(),
                name.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut()
            ),
            Z_ERR_NULL,
            "a null schema"
        );
    }
    drop_schema(&mut s);
    drop_catalog(&mut c);
}

#[test]
fn values_set_by_path_encode_to_their_bytes_and_decode_back() {
    let _program = crate::programs::admit();
    let mut c = catalog();
    let mut s = schema(SCHEMA_SET).expect("the schema reads");
    let mut p = payload(&c, POSE, &s, "syn.door.Pose").expect("the payload is made");
    assert_eq!(set_uint(&mut p, "serial", 150), Z_OK);
    assert_eq!(set_int(&mut p, "offset", -2), Z_OK);
    assert_eq!(set_string(&mut p, "label", "hi"), Z_OK);
    assert_eq!(set_int(&mut p, "origin.x", -3), Z_OK);
    assert_eq!(
        encoded(&p),
        [
            0x08, 0x96, 0x01, // serial
            0x10, 0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, // offset: -2
            0x2A, 0x02, b'h', b'i', // label
            0x42, 0x02, 0x08, 0x05, // origin { x: -3 }, zigzagged
        ]
    );

    assert_eq!(set_double(&mut p, "weight", 1.5), Z_OK);
    assert_eq!(set_bool(&mut p, "lit", true), Z_OK);
    assert_eq!(set_bytes(&mut p, "blob", &[1, 2, 3]), Z_OK);
    assert_eq!(set_string(&mut p, "tone", "TONE_COLD"), Z_OK);
    assert_eq!(set_int(&mut p, "path[0].y", 4), Z_OK);
    let sent = encoded(&p);

    let mut q = payload(&c, POSE, &s, "syn.door.Pose").expect("the payload is made");
    unsafe {
        assert_eq!(
            zext_message_payload_decode(
                loan_mut(&mut q),
                sent.as_ptr(),
                sent.len(),
                std::ptr::null_mut()
            ),
            Z_OK
        );
    }
    assert_eq!(get_uint(&q, "serial"), Ok(150));
    assert_eq!(get_int(&q, "offset"), Ok(-2));
    assert_eq!(get_int(&q, "origin.x"), Ok(-3));
    assert_eq!(get_int(&q, "path[0].y"), Ok(4));
    assert_eq!(get_int(&q, "tone"), Ok(2));
    let weight = text("weight");
    let lit = text("lit");
    let tone = text("tone");
    let blob = text("blob");
    unsafe {
        let mut real = 0f64;
        assert_eq!(
            zext_message_payload_get_double(
                loan(&q),
                weight.as_ptr(),
                &mut real,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(real.to_bits(), 1.5f64.to_bits());
        let mut flag = false;
        assert_eq!(
            zext_message_payload_get_bool(loan(&q), lit.as_ptr(), &mut flag, std::ptr::null_mut()),
            Z_OK
        );
        assert!(flag);

        let mut name = [0u8; 16];
        let mut len = 0usize;
        assert_eq!(
            zext_message_payload_get_string(
                loan(&q),
                tone.as_ptr(),
                name.as_mut_ptr().cast(),
                name.len(),
                &mut len,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(
            CStr::from_ptr(name.as_ptr().cast()).to_str(),
            Ok("TONE_COLD")
        );
        assert_eq!(len, 9);

        let mut bytes = [0u8; 8];
        assert_eq!(
            zext_message_payload_get_bytes(
                loan(&q),
                blob.as_ptr(),
                bytes.as_mut_ptr(),
                bytes.len(),
                &mut len,
                std::ptr::null_mut()
            ),
            Z_OK
        );
        assert_eq!(&bytes[..len], &[1, 2, 3]);
    }
    assert_eq!(
        encoded(&q),
        sent,
        "the decoded payload encodes the same bytes"
    );
    drop_payload(&mut q);
    drop_payload(&mut p);
    drop_schema(&mut s);
    drop_catalog(&mut c);
}

#[test]
fn each_refusal_is_its_own_code_and_leaves_its_sentence() {
    let _program = crate::programs::admit();
    let mut c = catalog();
    let mut s = schema(SCHEMA_SET).expect("the schema reads");
    let mut p = payload(&c, POSE, &s, "syn.door.Pose").expect("the payload is made");
    let nosuch = text("nosuch");
    let (rc, why) = said(|refusal| unsafe {
        zext_message_payload_set_int(loan_mut(&mut p), nosuch.as_ptr(), 1, refusal)
    });
    assert_eq!(rc, ZEXT_ERR_PAYLOAD_PATH);
    let (path, reason) = (String::new(), String::new());
    assert_eq!(why, rule(Refusal::Path { path, reason }));
    assert_eq!(set_double(&mut p, "serial", 1.0), ZEXT_ERR_PAYLOAD_TYPE);
    assert_eq!(set_int(&mut p, "offset", 1 << 40), ZEXT_ERR_PAYLOAD_RANGE);
    assert_eq!(
        set_int(&mut p, "path[1].x", 1),
        ZEXT_ERR_PAYLOAD_RANGE,
        "an element past the end of an empty list"
    );
    assert_eq!(get_uint(&p, "stamp"), Err(ZEXT_ERR_PAYLOAD_ABSENT));
    let truncated = [0x08u8];
    let (rc, why) = said(|refusal| unsafe {
        zext_message_payload_decode(
            loan_mut(&mut p),
            truncated.as_ptr(),
            truncated.len(),
            refusal,
        )
    });
    assert_eq!(rc, ZEXT_ERR_PAYLOAD_WIRE);
    assert!(!why.is_empty(), "a refused decode says why");
    // A call that is not refused leaves its refusal in the null state.
    let stamp = text("stamp");
    let (rc, why) = said(|refusal| unsafe {
        zext_message_payload_set_uint(loan_mut(&mut p), stamp.as_ptr(), 0, refusal)
    });
    assert_eq!((rc, why.as_str()), (Z_OK, ""));
    // A refusal the payload cannot explain writes no sentence either.
    let (rc, why) = said(|refusal| unsafe {
        zext_message_payload_set_uint(loan_mut(&mut p), std::ptr::null(), 0, refusal)
    });
    assert_eq!((rc, why.as_str()), (Z_ERR_NULL, ""));
    assert_eq!(get_uint(&p, "stamp"), Ok(0));
    assert_eq!(
        encoded(&p),
        [0x50, 0x00],
        "a field with presence is written at zero"
    );

    // A buffer too small is told with the size it needs, and nothing is written.
    assert_eq!(set_string(&mut p, "label", "seven!!"), Z_OK);
    let label = text("label");
    let mut room = [0x55u8; 4];
    let mut len = 0usize;
    let (rc, why) = said(|refusal| unsafe {
        zext_message_payload_get_string(
            loan(&p),
            label.as_ptr(),
            room.as_mut_ptr().cast(),
            room.len(),
            &mut len,
            refusal,
        )
    });
    assert_eq!(rc, Z_ERR_OVERFLOW);
    assert!(!why.is_empty(), "a buffer too short leaves a sentence");
    assert_eq!(len, 7);
    assert!(room.iter().all(|&b| b == 0x55));
    drop_payload(&mut p);
    drop_schema(&mut s);
    drop_catalog(&mut c);
}

#[test]
fn a_null_argument_or_a_gravestone_is_refused() {
    let _program = crate::programs::admit();
    let mut c = catalog();
    let mut s = schema(SCHEMA_SET).expect("the schema reads");
    let mut p = payload(&c, POSE, &s, "syn.door.Pose").expect("the payload is made");
    let serial = text("serial");
    let bad = [0xFFu8, 0];
    unsafe {
        assert_eq!(
            zext_message_payload_set_int(
                loan_mut(&mut p),
                std::ptr::null(),
                1,
                std::ptr::null_mut()
            ),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_message_payload_set_bytes(
                loan_mut(&mut p),
                serial.as_ptr(),
                std::ptr::null(),
                2,
                std::ptr::null_mut()
            ),
            Z_ERR_NULL
        );
        assert_eq!(
            zext_message_payload_set_string(
                loan_mut(&mut p),
                serial.as_ptr(),
                bad.as_ptr().cast(),
                std::ptr::null_mut()
            ),
            Z_EINVAL
        );
        assert_eq!(
            zext_message_payload_get_int(
                loan(&p),
                serial.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            Z_ERR_NULL
        );
        let mut written = 0usize;
        assert_eq!(
            zext_message_payload_encode(
                loan(&p),
                std::ptr::null_mut(),
                4,
                &mut written,
                std::ptr::null_mut()
            ),
            Z_ERR_NULL,
            "a null buffer with a capacity"
        );
    }
    drop_payload(&mut p);
    assert_eq!(set_int(&mut p, "serial", 1), Z_ERR_NULL, "the gravestone");
    drop_schema(&mut s);
    drop_catalog(&mut c);
}

#[test]
fn a_list_is_counted_and_an_element_cleared() {
    let _program = crate::programs::admit();
    let mut c = catalog();
    let mut s = schema(SCHEMA_SET).expect("the schema reads");
    let mut p = payload(&c, POSE, &s, "syn.door.Pose").expect("the payload is made");
    assert_eq!(set_int(&mut p, "path[0].x", 1), Z_OK);
    assert_eq!(set_int(&mut p, "path[1].x", 2), Z_OK);
    assert_eq!(count(&p, "path"), Ok(2));
    assert_eq!(count(&p, "serial"), Err(ZEXT_ERR_PAYLOAD_PATH));
    let first = text("path[0]");
    unsafe {
        assert_eq!(
            zext_message_payload_clear(loan_mut(&mut p), first.as_ptr(), std::ptr::null_mut()),
            Z_OK
        );
    }
    assert_eq!(count(&p, "path"), Ok(1));
    assert_eq!(get_int(&p, "path[0].x"), Ok(2));
    unsafe {
        assert_eq!(zext_message_payload_reset(loan_mut(&mut p)), Z_OK);
    }
    assert_eq!(encoded(&p), Vec::<u8>::new());
    drop_payload(&mut p);
    drop_schema(&mut s);
    drop_catalog(&mut c);
}

/// The storage a payload of `fields` values and `bytes` bytes takes, or the door's refusal, the
/// size it wrote then being 0.
fn storage_size(fields: usize, bytes: usize) -> Result<usize, ZResult> {
    let mut size = usize::MAX;
    // SAFETY: a local out.
    match unsafe { zext_message_payload_storage_size(fields, bytes, &mut size) } {
        Z_OK => Ok(size),
        refused => {
            assert_eq!(size, 0, "a refused size writes 0");
            Err(refused)
        }
    }
}

/// A payload keeps its values in the storage the program sized: the storage is refused short of
/// its size, a value past its slots or its bytes is refused with nothing changed, and bytes whose
/// values do not fit it leave the payload empty.
#[test]
fn a_payload_holds_what_its_storage_was_sized_for_and_refuses_past_it() {
    let _program = crate::programs::admit();
    let mut c = catalog();
    let mut s = schema(SCHEMA_SET).expect("the schema reads");

    assert_eq!(storage_size(0, 0), Ok(0));
    assert_eq!(storage_size(0, 9), Ok(9));
    assert!(
        storage_size(2, 9).unwrap() > storage_size(1, 9).unwrap(),
        "each value takes room"
    );
    assert_eq!(
        storage_size(usize::MAX, 1),
        Err(Z_ERR_SYSTEM_OUT_OF_MEMORY),
        "a size past the address space"
    );
    // SAFETY: no out is named.
    assert_eq!(
        unsafe { zext_message_payload_storage_size(2, 8, std::ptr::null_mut()) },
        Z_ERR_NULL
    );

    // As much storage as its size holds the payload wherever it starts, and is the program's again
    // from the payload's drop; a byte fewer is refused, by the code alone.
    unsafe extern "C" fn two_and_eight(out: *mut usize) -> ZResult {
        // SAFETY: the storage's own count.
        unsafe { zext_message_payload_storage_size(2, 8, out) }
    }
    let options = zext_message_payload_options_t {
        struct_size: core::mem::size_of::<zext_message_payload_options_t>(),
        fields: 2,
        bytes: 8,
    };
    let holds = |at, len| {
        let made = made_with((at, len), &c, POSE, &s, "syn.door.Pose", &options);
        let mut payload = match made {
            Ok(payload) => payload,
            Err((rc, why)) => {
                assert_eq!(why, "", "the code says it");
                return rc;
            }
        };
        assert_eq!(set_uint(&mut payload, "serial", 150), Z_OK);
        assert_eq!(set_string(&mut payload, "label", "12345678"), Z_OK);
        assert_eq!(encoded(&payload).len(), 3 + 2 + 8);
        drop_payload(&mut payload);
        Z_OK
    };
    // SAFETY: the payload is dropped before each call answers.
    unsafe { lies_in_what_it_was_told(two_and_eight, holds) };

    let size = storage_size(2, 8).unwrap();
    let storage = ProgramStorage::holding(size, 1);
    let (at, none) = (storage.at(), std::ptr::null_mut());
    let refused = |lent, options| {
        made_with(lent, &c, POSE, &s, "syn.door.Pose", options)
            .expect_err("refused")
            .0
    };
    assert_eq!(refused((at, size), std::ptr::null()), Z_ERR_NULL);
    assert_eq!(refused((none, size), &options), Z_ERR_NULL);
    let past = zext_message_payload_options_t {
        fields: usize::MAX,
        ..options
    };
    assert_eq!(refused((at, size), &past), Z_EINVAL, "more than any has");
    let nothing = zext_message_payload_options_t {
        fields: 0,
        bytes: 0,
        ..options
    };
    let mut empty = made_with((none, 0), &c, POSE, &s, "syn.door.Pose", &nothing)
        .expect("a payload of nothing takes no storage");
    assert_eq!(set_uint(&mut empty, "serial", 1), Z_ERR_OVERFLOW);
    drop_payload(&mut empty);

    // One slot: the second value is refused and the first is as it was.
    let mut one = payload_holding(&c, POSE, &s, "syn.door.Pose", 1, 0).expect("made");
    assert_eq!(set_uint(&mut one, "serial", 150), Z_OK);
    let offset = text("offset");
    let (rc, why) = said(|refusal| unsafe {
        zext_message_payload_set_int(loan_mut(&mut one), offset.as_ptr(), 1, refusal)
    });
    assert_eq!(rc, Z_ERR_OVERFLOW);
    assert!(!why.is_empty(), "the refusal writes its sentence");
    assert_eq!(get_uint(&one, "serial"), Ok(150));
    assert_eq!(encoded(&one), [0x08, 0x96, 0x01]);

    // Three bytes: a string past them is refused and the one held is kept.
    let mut few = payload_holding(&c, POSE, &s, "syn.door.Pose", 4, 3).expect("made");
    assert_eq!(set_string(&mut few, "label", "ab"), Z_OK);
    assert_eq!(set_string(&mut few, "label", "abcdef"), Z_ERR_OVERFLOW);
    assert_eq!(encoded(&few), [0x2A, 0x02, b'a', b'b']);

    // Bytes of two values decoded into one slot leave the payload empty.
    let mut wide = payload(&c, POSE, &s, "syn.door.Pose").expect("made");
    assert_eq!(set_uint(&mut wide, "serial", 150), Z_OK);
    assert_eq!(set_int(&mut wide, "offset", 1), Z_OK);
    let sent = encoded(&wide);
    assert_eq!(sent, [0x08, 0x96, 0x01, 0x10, 0x01]);
    unsafe {
        assert_eq!(
            zext_message_payload_decode(
                loan_mut(&mut one),
                sent.as_ptr(),
                sent.len(),
                std::ptr::null_mut()
            ),
            Z_ERR_OVERFLOW
        );
    }
    assert_eq!(
        encoded(&one),
        Vec::<u8>::new(),
        "the refused decode left it empty"
    );

    drop_payload(&mut wide);
    drop_payload(&mut few);
    drop_payload(&mut one);
    drop_schema(&mut s);
    drop_catalog(&mut c);
}

// The text door, in a build that links the text reader: the same schema read from the file the
// descriptor set was compiled from, and the refusals of its text.
#[cfg(feature = "proto-text")]
#[test]
fn a_schema_read_from_its_text_is_the_compiled_one_and_its_refusals_are_codes() {
    let _program = crate::programs::admit();
    let mut c = catalog();
    let mut s = schema_text(SCHEMA.as_bytes()).expect("the text reads");
    let mut p = payload(&c, POSE, &s, "syn.door.Pose").expect("the payload is made");
    assert_eq!(set_uint(&mut p, "serial", 150), Z_OK);
    assert_eq!(set_string(&mut p, "label", "hi"), Z_OK);
    assert_eq!(encoded(&p), [0x08, 0x96, 0x01, 0x2a, 0x02, b'h', b'i']);
    drop_payload(&mut p);
    drop_schema(&mut s);
    drop_catalog(&mut c);

    let (rc, why) = schema_text(b"syntax = \"proto3\";\nmessage Broken {\n").expect_err("refused");
    assert_eq!(rc, Z_ERR_CONFIG_INVALID_VALUE);
    assert!(
        why.contains("syn/door.proto"),
        "the diagnostic names the file: {why}"
    );
    assert_eq!(schema_text(&[0xFF, 0xFE]).expect_err("refused").0, Z_EINVAL);
    unsafe {
        let mut this: zext_owned_payload_schema_t = std::mem::zeroed();
        assert_eq!(
            zext_payload_schema_new(&mut this, std::ptr::null(), 1, std::ptr::null_mut()),
            Z_ERR_NULL,
            "a null file list with a count"
        );
    }
}
