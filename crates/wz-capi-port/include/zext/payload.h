/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/payload.h -- the payload of a catalog message, and the instance a
 * sample is, read from fields of its payload.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_PAYLOAD_H
#define INCLUDE_ZEXT_PAYLOAD_H

#include "api.h"
#include "errors.h"
#include "e2e.h"
#include "catalog.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ================================================ constants */

/* What became of one sample (zext_instance_key_t status). */
typedef uint8_t zext_instance_key_status_t;
/* instance is its index */
#define ZEXT_INSTANCE_KEY_INDEXED ((zext_instance_key_status_t)0)
/* not a message of the schema, or a frame shorter than its header */
#define ZEXT_INSTANCE_KEY_UNDECODABLE ((zext_instance_key_status_t)1)
/* field names the absent key field */
#define ZEXT_INSTANCE_KEY_ABSENT ((zext_instance_key_status_t)2)
/* field names the key field whose value is in no list */
#define ZEXT_INSTANCE_KEY_NOT_LISTED ((zext_instance_key_status_t)3)

/* What became of the instance's last value (zext_instance_key_t last). */
typedef uint8_t zext_instance_key_last_t;
/* none kept, or dropped */
#define ZEXT_INSTANCE_KEY_LAST_NOT_KEPT ((zext_instance_key_last_t)0)
/* the payload is now its last */
#define ZEXT_INSTANCE_KEY_LAST_RECORDED ((zext_instance_key_last_t)1)
/* the frame is not intact */
#define ZEXT_INSTANCE_KEY_LAST_NOT_INTACT ((zext_instance_key_last_t)2)
/* longer than an instance's room */
#define ZEXT_INSTANCE_KEY_LAST_TOO_LONG ((zext_instance_key_last_t)3)

/* ================================================ instance keys (instance-key)
 */

/* Which instance of a message a sample is, read from fields of its payload.
 * A message is published on one key expression whatever its instance; a
 * KEYER names up to the process's INSTANCE_KEY_FIELDS fields of the payload's
 * protobuf message (integers, enumerations by their numbers, or strings), read
 * through the program's schema, and the values each may take. The
 * instance of a sample is the position of its values in the product of those
 * lists, row-major (the last field varies fastest), at most the process's
 * INSTANCES_PER_MESSAGE of them (zext_runtime_limits_apply_document); it is never on the wire. A node makes one
 * keyer per message and direction, with the values it sends or receives.
 *
 * A sample of no instance is DROPPED and counted: its payload is not a message
 * of the schema, a key field that has presence is absent (a field without
 * presence reads as 0 or the empty string), or a value is in no list. Drops are
 * reported at the rate the description states: the first after a quiet
 * interval carries the count since the last report, and with the event-ring
 * capability each report is also an event of ZEXT_EVENT_SOURCE_
 * INSTANCE_KEY_DROPPED.
 *
 * The instance is the STREAM of the end-to-end functions: with e2e-receiver,
 * zext_instance_keyer_judge judges a frame in the receiver's stream of the
 * instance its payload is; with e2e-sender, zext_instance_keyer_protect
 * protects a payload on the sender's counter stream of its instance. A receiver
 * that keeps its streams per sender (e2e-sender-demux) is refused: instance
 * keys and sender slots are exclusive on one message. The last value of each
 * instance is kept in storage the program gives.
 *
 * THE SCHEMA is the FileDescriptorSet protoc compiles the program's .proto
 * files into when the program is built (protoc --include_imports -o), handed
 * over as bytes. A build with the proto-text capability (ZEXT_FEATURE_PROTO_TEXT
 * of the config.h of the library's build) also reads the files' text itself,
 * through zext_proto_file_t; a build without it links no text reader, and
 * the functions that read text are not declared.
 *
 * OWNERSHIP AND THREADS. As for the end-to-end functions. The judging and
 * protecting functions hold the keyer's lock, then the receiver's or the
 * sender's. Stable. */

/* One .proto file: the name other files import it by, and its text, both
 * NUL-terminated UTF-8, borrowed for the call. Two pointers, and stays so, as
 * an array of files the program allocates is strided by it: a file that needs
 * more is a new type. */
typedef struct zext_proto_file_t {
  const char *name;
  const char *text;
} zext_proto_file_t;

typedef struct zext_owned_instance_keyer_t {
  void *_handle;
} zext_owned_instance_keyer_t;
typedef struct zext_loaned_instance_keyer_t {
  void *_handle;
} zext_loaned_instance_keyer_t;
typedef struct zext_moved_instance_keyer_t {
  zext_owned_instance_keyer_t _this;
} zext_moved_instance_keyer_t;

/* The options of a keyer, read by the functions that size and make one under
 * SIZED STRUCTS (zext.h): the last value it keeps of each instance. The
 * program takes the defaults from zext_instance_keyer_options_default. */
typedef struct zext_instance_keyer_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t value_capacity; /* the longest last value kept; 0 keeps none */
} zext_instance_keyer_options_t;

/* What a keyer read of one sample, written by the functions that key a
 * payload: the instance it is, or why it is none, and the drops it reports. */
typedef struct zext_instance_key_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t instance;  /* for _INDEXED */
  uint64_t dropped; /* when reported, the drops since the last report */
  uint32_t field;   /* for _ABSENT and _NOT_LISTED, in the description's order */
  zext_instance_key_status_t status;
  bool reported; /* this drop carries the report of the drops since the last
                    one */
  zext_instance_key_last_t last;
  uint8_t reserved;
} zext_instance_key_t;

/* How many samples a keyer dropped, by reason. */
typedef struct zext_instance_keyer_counts_t {
  size_t struct_size; /* sizeof this struct, set by the program */
#if SIZE_MAX == 0xFFFFFFFFu
  uint32_t reserved_size; /* zero; struct_size takes 8 bytes on every target */
#endif
  uint64_t undecodable; /* ZEXT_INSTANCE_KEY_UNDECODABLE */
  uint64_t absent;      /* ZEXT_INSTANCE_KEY_ABSENT */
  uint64_t not_listed;  /* ZEXT_INSTANCE_KEY_NOT_LISTED */
} zext_instance_keyer_counts_t;

/* Write the defaults of a keyer's options no further than struct_size: no
 * last values kept. */
#if defined(ZEXT_FEATURE_INSTANCE_KEY) && ZEXT_FEATURE_INSTANCE_KEY == 1
ZEXT_API void ZEXT_CALL
zext_instance_keyer_options_default(zext_instance_keyer_options_t *this_);

/* The storage a keyer of instances takes under options, wherever it starts:
 * the room of each instance's last value, 0 for a keyer that keeps none, as
 * for NULL options. instances is the product of the lists of the description;
 * zext_instance_keyer_get_instances answers it of a keyer made with no last
 * values. *out is 0 on every error. Z_OK; Z_EINVAL for no instance;
 * ZEXT_ERR_NULL for a NULL out; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a size past
 * what an object may take.
 * Since revision @abi-revision(keyer-storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL zext_instance_keyer_storage_size(
    size_t instances, const zext_instance_keyer_options_t *options,
    size_t *out);

/* A keyer built in the storage_len bytes at storage, which may start at any
 * address and hold anything, and are the program's again once the keyer is
 * dropped; not read, and may be NULL, for a keyer that keeps no last values.
 * It is of the message description names, over the schema in the len bytes at
 * bytes, a FileDescriptorSet. description is JSON:
 *   {"message": "<full name, package included>",
 *    "fields": [{"path": "<field>" or "<holder>.<field>",
 *                "values": [<integer>, {"range": [<low>, <high>]}, ...]
 *                          or ["<string>", ...]}, ...],
 *    "report_interval_ms": <n>}
 * options may be NULL (no last values). On ZEXT_ERR_CONFIG_INVALID_VALUE (-89),
 * for a schema or a description that is refused, refusal (which may be NULL)
 * holds the reason, beginning schema or description, or naming the limit
 * exceeded. ZEXT_ERR_NULL (-127) for a NULL argument the call
 * needs, NULL bytes with a length, or NULL storage with a value_capacity;
 * Z_EINVAL (-75) for a description that is not UTF-8, or a storage_len short
 * of what zext_instance_keyer_storage_size answers for the instances of the
 * description; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY (-78), refusal left null, when the
 * heap has no room for the keyer or for the reason.
 * Since revision @abi-revision(keyer-storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL zext_instance_keyer_from_descriptor_set_in(
    zext_owned_instance_keyer_t *this_, void *storage, size_t storage_len,
    const uint8_t *bytes, size_t len, const char *description,
    const zext_instance_keyer_options_t *options, z_owned_string_t *refusal);
#if defined(ZEXT_FEATURE_PROTO_TEXT) && ZEXT_FEATURE_PROTO_TEXT == 1
/* The same keyer, in the len bytes at storage, over the file_count .proto
 * files (every one is read, with what it imports), in a build with proto-text. ZEXT_ERR_NULL also for NULL files
 * with a count or a file with a NULL name or text; Z_EINVAL for any text that
 * is not UTF-8.
 * Since revision @abi-revision(keyer-storage-told-its-length). */
ZEXT_API z_result_t ZEXT_CALL zext_instance_keyer_new_in(
    zext_owned_instance_keyer_t *this_, void *storage, size_t len,
    const zext_proto_file_t *files, size_t file_count, const char *description,
    const zext_instance_keyer_options_t *options, z_owned_string_t *refusal);
#endif
/* How many instances the keyer's lists make: the streams a receiver or a
 * sender it is used with needs. ZEXT_ERR_NULL for a NULL argument. */
ZEXT_API z_result_t ZEXT_CALL
zext_instance_keyer_get_instances(const zext_loaned_instance_keyer_t *this_,
                                  size_t *out);
/* The instance payload, received or about to be sent at now_ms, is; an
 * indexed payload becomes the instance's last value. Z_OK whatever out says. */
ZEXT_API z_result_t ZEXT_CALL
zext_instance_keyer_index(const zext_loaned_instance_keyer_t *this_,
                          const uint8_t *payload, size_t len, uint64_t now_ms,
                          zext_instance_key_t *out);
/* The report of the drops held since the last one, when the interval has
 * passed, written to out: the latest drop's reason and the count. Z_OK;
 * ZEXT_ERR_NOT_FOUND when none is due, and ZEXT_ERR_NULL for a NULL or dropped
 * keyer, out zeroed then; ZEXT_ERR_NULL for a NULL out and Z_EINVAL for a
 * struct_size short of the base, nothing written then. Since revision
 * @abi-revision(renamed-past-a-changed-answer). */
ZEXT_API z_result_t ZEXT_CALL
zext_instance_keyer_flush_report(const zext_loaned_instance_keyer_t *this_,
                                 uint64_t now_ms, zext_instance_key_t *out);
/* The drops by reason, into out. ZEXT_ERR_NULL for a NULL argument; Z_EINVAL
 * for a struct_size short of the base, nothing written then. */
ZEXT_API z_result_t ZEXT_CALL
zext_instance_keyer_get_counts(const zext_loaned_instance_keyer_t *this_,
                               zext_instance_keyer_counts_t *out);
/* Copy an instance's last value: Z_OK; Z_CHANNEL_NODATA (2) before its first;
 * ZEXT_ERR_OVERFLOW (-74) when capacity is short (len is the value's length);
 * Z_EINVAL for an instance the keyer has not or a keyer without storage. */
ZEXT_API z_result_t ZEXT_CALL
zext_instance_keyer_get_last(const zext_loaned_instance_keyer_t *this_,
                             size_t instance, uint8_t *out, size_t capacity,
                             size_t *len);
/* Make value an instance's last value (what a publisher sends before its
 * first, say). ZEXT_ERR_OVERFLOW for a value longer than an instance's room. */
ZEXT_API z_result_t ZEXT_CALL
zext_instance_keyer_set_last(zext_loaned_instance_keyer_t *this_,
                             size_t instance, const uint8_t *value, size_t len);
/* With e2e-receiver: judge frame in receiver's stream of the instance its
 * payload (what follows the receiver's header) is. Z_OK whatever key and
 * verdict say; verdict is zeroed for a dropped frame, which moves nothing.
 * ZEXT_ERR_CONFIG_INVALID_VALUE for a receiver kept per sender or with fewer
 * streams than the keyer has instances. */
#if defined(ZEXT_FEATURE_E2E_RECEIVER) && ZEXT_FEATURE_E2E_RECEIVER == 1
ZEXT_API z_result_t ZEXT_CALL
zext_instance_keyer_judge(const zext_loaned_instance_keyer_t *this_,
                          const zext_loaned_e2e_receiver_t *receiver,
                          const uint8_t *frame, size_t len, uint64_t now_ms,
                          zext_instance_key_t *key,
                          zext_e2e_verdict_t *verdict);
#endif
/* With e2e-sender: protect payload on sender's counter stream of its
 * instance. Z_EINVAL when the payload is no instance (key says why; nothing is
 * built and no counter value consumed); ZEXT_ERR_OVERFLOW when capacity is
 * short; ZEXT_ERR_CONFIG_INVALID_VALUE for a sender with fewer streams than the
 * keyer has instances. */
#if defined(ZEXT_FEATURE_E2E_SENDER) && ZEXT_FEATURE_E2E_SENDER == 1
ZEXT_API z_result_t ZEXT_CALL
zext_instance_keyer_protect(const zext_loaned_instance_keyer_t *this_,
                            const zext_loaned_e2e_sender_t *sender,
                            const uint8_t *payload, size_t len, uint64_t now_ms,
                            uint8_t *out, size_t capacity, size_t *written,
                            uint64_t *counter, zext_instance_key_t *key);
#endif
ZEXT_API const zext_loaned_instance_keyer_t *ZEXT_CALL
zext_instance_keyer_loan(const zext_owned_instance_keyer_t *this_);
ZEXT_API zext_loaned_instance_keyer_t *ZEXT_CALL
zext_instance_keyer_loan_mut(zext_owned_instance_keyer_t *this_);
ZEXT_API zext_moved_instance_keyer_t *ZEXT_CALL
zext_instance_keyer_move(zext_owned_instance_keyer_t *this_);
/* The storage of the last values is the program's again once it returns. */
ZEXT_API void ZEXT_CALL
zext_instance_keyer_drop(zext_moved_instance_keyer_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_instance_keyer_null(zext_owned_instance_keyer_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_instance_keyer_check(const zext_owned_instance_keyer_t *this_);
#endif /* ZEXT_FEATURE_INSTANCE_KEY */

/* ================================================ the payload of a catalog message
 *
 * A catalog message's payload set and read field by field, under .proto
 * files the program hands over when it runs: a program that knows its
 * messages by name and its fields by path, with no code generated for them.
 * It reads a SCHEMA once (the FileDescriptorSet protoc compiled the .proto
 * files into, or with proto-text every file of zext_proto_file_t, with what
 * each imports), makes a PAYLOAD for message index of a catalog, naming the
 * message type of the schema it is (its full name, package included), sets
 * values at field paths, encodes the protobuf bytes to put on the key
 * zext_message_payload_get_key_expr gives, decodes the bytes a sample carries
 * and reads values back. Requires: message-payload, which implies
 * message-catalog. Stable.
 *
 * A PATH names a field as the .proto file spells it, a field inside a message
 * field as holder.field, and an element of a repeated field by its index:
 * "origin.x", "path[2].y", "tags[0]". A value is set and read with an index
 * on a repeated field, which is counted and cleared without one. An element
 * is replaced below the list's length and appended at it. A map field and a
 * group are not addressed; a decoded map, and every field the schema does not
 * know, is kept as its wire bytes and encoded again.
 *
 * A VALUE goes into a field of its kind only: an integer into an integer or
 * enum field it fits (a closed proto2 enum takes only its values' numbers), a
 * double into a float or a double (a finite one a float cannot hold is
 * refused), a string into a string or into an enum by its value's name, bytes
 * into bytes. Setting a member of a oneof clears the others. A field that is
 * not set reads as protobuf reads it: one without presence (a proto3 singular
 * field not optional, not in a oneof, not a message) as its default, one with
 * presence, or any field of a message that is not there, as
 * ZEXT_ERR_PAYLOAD_ABSENT. The bytes are written in ascending field
 * number, a field without presence left out at its default, repeated numbers
 * packed in proto3 and unpacked in proto2 unless [packed = ...] says
 * otherwise; a proto2 required field that is not set refuses the encoding.
 *
 * A refused call returns a ZEXT_ERR_PAYLOAD_* code (errors.h), or
 * ZEXT_ERR_OVERFLOW (-74) for a buffer too small or a storage with no room
 * left, and changes nothing, except a decode whose values do not fit the
 * storage, which leaves the payload empty. Every function that can be refused
 * takes refusal last, which may be NULL: it holds the sentence of that call's
 * refusal, and the null state otherwise.
 *
 * STORAGE. A payload keeps its values in storage the program gives when it
 * makes the payload, the program's until the payload is dropped: fields
 * values (each value, each element of a repeated field, each message field
 * holding others and each field kept as the wire wrote it takes one) and
 * bytes bytes of strings, bytes and kept fields, in the size
 * zext_message_payload_storage_size gives for them. Setting, encoding,
 * decoding and reading then take nothing from the heap.
 *
 * OWNERSHIP AND THREADS. A schema does not change once read and each payload
 * holds the schema it was made from, so a schema may be dropped while its
 * payloads live. A payload may be called from several threads, one call at a
 * time: each call holds its lock.
 * @arm(single-threaded)
 * A call of a session's functions on another thread meanwhile is a second call
 * at once (session.h).
 * @arm-end
 */

typedef struct zext_owned_payload_schema_t {
  void *_handle;
} zext_owned_payload_schema_t;
typedef struct zext_loaned_payload_schema_t {
  void *_handle;
} zext_loaned_payload_schema_t;
typedef struct zext_moved_payload_schema_t {
  zext_owned_payload_schema_t _this;
} zext_moved_payload_schema_t;

typedef struct zext_owned_message_payload_t {
  void *_handle;
} zext_owned_message_payload_t;
typedef struct zext_loaned_message_payload_t {
  void *_handle;
} zext_loaned_message_payload_t;
typedef struct zext_moved_message_payload_t {
  zext_owned_message_payload_t _this;
} zext_moved_message_payload_t;

/* Read the len bytes at bytes, a FileDescriptorSet (what protoc
 * --include_imports -o writes), into a schema. this_ holds the null state on
 * every error; on ZEXT_ERR_CONFIG_INVALID_VALUE (-89) refusal (which may be
 * NULL) holds why the bytes are refused. ZEXT_ERR_NULL (-127) for a NULL this_,
 * or NULL bytes with a length; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY (-78), refusal left
 * null, when the heap has no room for the schema or for the reason. */
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
ZEXT_API z_result_t ZEXT_CALL
zext_payload_schema_from_descriptor_set(zext_owned_payload_schema_t *this_,
                                        const uint8_t *bytes, size_t len,
                                        z_owned_string_t *refusal);
#endif
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1 && \
    defined(ZEXT_FEATURE_PROTO_TEXT) && ZEXT_FEATURE_PROTO_TEXT == 1
/* Read every file (each with what it imports) into a schema, in a build with
 * proto-text. As above, and refusal holds the text reader's diagnostic;
 * ZEXT_ERR_NULL also for NULL files with a count, or a file with a NULL name or
 * text; Z_EINVAL (-75) for text that is not UTF-8. */
ZEXT_API z_result_t ZEXT_CALL
zext_payload_schema_new(zext_owned_payload_schema_t *this_,
                        const zext_proto_file_t *files, size_t file_count,
                        z_owned_string_t *refusal);
#endif
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
ZEXT_API const zext_loaned_payload_schema_t *ZEXT_CALL
zext_payload_schema_loan(const zext_owned_payload_schema_t *this_);
ZEXT_API zext_moved_payload_schema_t *ZEXT_CALL
zext_payload_schema_move(zext_owned_payload_schema_t *this_);
ZEXT_API void ZEXT_CALL
zext_payload_schema_drop(zext_moved_payload_schema_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_payload_schema_null(zext_owned_payload_schema_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_payload_schema_check(const zext_owned_payload_schema_t *this_);
#endif

/* How a payload is made: how much its storage holds. */
typedef struct zext_message_payload_options_t {
  size_t struct_size; /* sizeof this struct, set by the program */
  size_t fields; /* values held at once */
  size_t bytes;  /* bytes of strings, bytes and kept fields held at once */
} zext_message_payload_options_t;

/* No value and no byte. */
#if defined(ZEXT_FEATURE_MESSAGE_PAYLOAD) && ZEXT_FEATURE_MESSAGE_PAYLOAD == 1
ZEXT_API void ZEXT_CALL
zext_message_payload_options_default(zext_message_payload_options_t *this_);

/* The storage a payload of fields values and bytes bytes takes, wherever it
 * begins, written to out (0 for no value and no byte, and on every error).
 * Z_OK; ZEXT_ERR_NULL for a NULL out; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY for a size
 * past what an object may take. */
ZEXT_API z_result_t ZEXT_CALL zext_message_payload_storage_size(size_t fields,
                                                                size_t bytes,
                                                                size_t *out);

/* An empty payload of message index of catalog, of the message type named
 * message in schema, keeping its values in the len bytes at storage, which may
 * start at any address and hold anything, and are the program's again once the
 * payload is dropped; storage may be NULL where the size is 0. options says how
 * much it holds. Z_OK; Z_EINVAL for a message the catalog has not, a name that
 * is not UTF-8, or a len short of what zext_message_payload_storage_size
 * answers for options; ZEXT_ERR_CONFIG_INVALID_VALUE for a name the schema has
 * no message of, refusal saying why; ZEXT_ERR_NULL for a NULL argument or a
 * NULL storage of a size; ZEXT_ERR_SYSTEM_OUT_OF_MEMORY when the heap has no
 * room for the payload. this_ holds the null state on every error.
 * Since revision @abi-revision(payload-storage-first). */
ZEXT_API z_result_t ZEXT_CALL zext_message_payload_new_in(
    zext_owned_message_payload_t *this_, void *storage, size_t len,
    const zext_loaned_message_catalog_t *catalog, size_t index,
    const zext_loaned_payload_schema_t *schema, const char *message,
    const zext_message_payload_options_t *options, z_owned_string_t *refusal);

/* The key expression the payload's message is put on, valid while the
 * payload lives; NULL for a NULL payload. */
ZEXT_API const char *ZEXT_CALL
zext_message_payload_get_key_expr(const zext_loaned_message_payload_t *this_);

/* Set the field path names. Z_OK; ZEXT_ERR_PAYLOAD_PATH, _TYPE or _RANGE;
 * ZEXT_ERR_OVERFLOW when the storage has no room for the value; Z_EINVAL for a
 * path or a string that is not UTF-8; ZEXT_ERR_NULL for a NULL argument (data
 * may be NULL with a len of 0). */
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_set_int(zext_loaned_message_payload_t *this_,
                             const char *path, int64_t value,
                             z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_set_uint(zext_loaned_message_payload_t *this_,
                              const char *path, uint64_t value,
                              z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_set_double(zext_loaned_message_payload_t *this_,
                                const char *path, double value,
                                z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_set_bool(zext_loaned_message_payload_t *this_,
                              const char *path, bool value,
                              z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_set_string(zext_loaned_message_payload_t *this_,
                                const char *path, const char *value,
                                z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_set_bytes(zext_loaned_message_payload_t *this_,
                               const char *path, const uint8_t *data,
                               size_t len, z_owned_string_t *refusal);

/* Read the field path names into out, which is written only on Z_OK.
 * ZEXT_ERR_PAYLOAD_PATH, _TYPE, _RANGE or _ABSENT; Z_EINVAL; ZEXT_ERR_NULL.
 * The string function writes the text and a NUL, the bytes function the bytes,
 * and len their length (without the NUL); when capacity is too small they
 * answer ZEXT_ERR_OVERFLOW with len set and out untouched, so a capacity of 0
 * asks for the length. The string function reads an enum field as its value's
 * name. */
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_get_int(const zext_loaned_message_payload_t *this_,
                             const char *path, int64_t *out,
                             z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_get_uint(const zext_loaned_message_payload_t *this_,
                              const char *path, uint64_t *out,
                              z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_get_double(const zext_loaned_message_payload_t *this_,
                                const char *path, double *out,
                                z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_get_bool(const zext_loaned_message_payload_t *this_,
                              const char *path, bool *out,
                              z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_get_string(const zext_loaned_message_payload_t *this_,
                                const char *path, char *out, size_t capacity,
                                size_t *len, z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_get_bytes(const zext_loaned_message_payload_t *this_,
                               const char *path, uint8_t *out, size_t capacity,
                               size_t *len, z_owned_string_t *refusal);

/* How many elements the repeated field path names holds (0 inside a message
 * that is not there); clear the field, or the one element, path names (the
 * elements after it moving down); clear every field. */
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_get_count(const zext_loaned_message_payload_t *this_,
                               const char *path, size_t *out,
                               z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_clear(zext_loaned_message_payload_t *this_,
                           const char *path, z_owned_string_t *refusal);
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_reset(zext_loaned_message_payload_t *this_);

/* The protobuf bytes of the payload into out, their count into written.
 * ZEXT_ERR_OVERFLOW when capacity is less, written then holding the count and
 * out untouched (a capacity of 0 asks for the size); ZEXT_ERR_PAYLOAD_ABSENT
 * for a required field not set; ZEXT_ERR_CONFIG_INVALID_VALUE for a packed
 * option the writer cannot act on. */
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_encode(const zext_loaned_message_payload_t *this_,
                            uint8_t *out, size_t capacity, size_t *written,
                            z_owned_string_t *refusal);
/* Replace the payload's values with those the bytes carry.
 * ZEXT_ERR_PAYLOAD_WIRE for bytes that are not a message of the schema,
 * the payload then as it was; ZEXT_ERR_OVERFLOW for values the storage has no
 * room for, the payload then empty. */
ZEXT_API z_result_t ZEXT_CALL
zext_message_payload_decode(zext_loaned_message_payload_t *this_,
                            const uint8_t *bytes, size_t len,
                            z_owned_string_t *refusal);
ZEXT_API const zext_loaned_message_payload_t *ZEXT_CALL
zext_message_payload_loan(const zext_owned_message_payload_t *this_);
ZEXT_API zext_loaned_message_payload_t *ZEXT_CALL
zext_message_payload_loan_mut(zext_owned_message_payload_t *this_);
ZEXT_API zext_moved_message_payload_t *ZEXT_CALL
zext_message_payload_move(zext_owned_message_payload_t *this_);
ZEXT_API void ZEXT_CALL
zext_message_payload_drop(zext_moved_message_payload_t *this_);
ZEXT_API void ZEXT_CALL
zext_internal_message_payload_null(zext_owned_message_payload_t *this_);
ZEXT_API bool ZEXT_CALL
zext_internal_message_payload_check(const zext_owned_message_payload_t *this_);
#endif

/* ================================================ pointer types of the functions */

typedef void (ZEXT_CALL *zext_pfn_instance_keyer_options_default_t)(
    zext_instance_keyer_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_storage_size_t)(
    size_t instances, const zext_instance_keyer_options_t *options,
    size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_from_descriptor_set_in_t)(
    zext_owned_instance_keyer_t *this_, void *storage, size_t storage_len,
    const uint8_t *bytes, size_t len, const char *description,
    const zext_instance_keyer_options_t *options, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_new_in_t)(
    zext_owned_instance_keyer_t *this_, void *storage, size_t len,
    const zext_proto_file_t *files, size_t file_count, const char *description,
    const zext_instance_keyer_options_t *options, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_get_instances_t)(
    const zext_loaned_instance_keyer_t *this_, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_index_t)(
    const zext_loaned_instance_keyer_t *this_, const uint8_t *payload,
    size_t len, uint64_t now_ms, zext_instance_key_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_flush_report_t)(
    const zext_loaned_instance_keyer_t *this_, uint64_t now_ms,
    zext_instance_key_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_get_counts_t)(
    const zext_loaned_instance_keyer_t *this_,
    zext_instance_keyer_counts_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_get_last_t)(
    const zext_loaned_instance_keyer_t *this_, size_t instance, uint8_t *out,
    size_t capacity, size_t *len);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_set_last_t)(
    zext_loaned_instance_keyer_t *this_, size_t instance, const uint8_t *value,
    size_t len);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_judge_t)(
    const zext_loaned_instance_keyer_t *this_,
    const zext_loaned_e2e_receiver_t *receiver, const uint8_t *frame,
    size_t len, uint64_t now_ms, zext_instance_key_t *key,
    zext_e2e_verdict_t *verdict);
typedef z_result_t (ZEXT_CALL *zext_pfn_instance_keyer_protect_t)(
    const zext_loaned_instance_keyer_t *this_,
    const zext_loaned_e2e_sender_t *sender, const uint8_t *payload, size_t len,
    uint64_t now_ms, uint8_t *out, size_t capacity, size_t *written,
    uint64_t *counter, zext_instance_key_t *key);
typedef const zext_loaned_instance_keyer_t *(
    ZEXT_CALL *zext_pfn_instance_keyer_loan_t)(
    const zext_owned_instance_keyer_t *this_);
typedef zext_loaned_instance_keyer_t *(
    ZEXT_CALL *zext_pfn_instance_keyer_loan_mut_t)(
    zext_owned_instance_keyer_t *this_);
typedef zext_moved_instance_keyer_t *(
    ZEXT_CALL *zext_pfn_instance_keyer_move_t)(
    zext_owned_instance_keyer_t *this_);
typedef void (ZEXT_CALL *zext_pfn_instance_keyer_drop_t)(
    zext_moved_instance_keyer_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_instance_keyer_null_t)(
    zext_owned_instance_keyer_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_instance_keyer_check_t)(
    const zext_owned_instance_keyer_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_payload_schema_from_descriptor_set_t)(
    zext_owned_payload_schema_t *this_, const uint8_t *bytes, size_t len,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_payload_schema_new_t)(
    zext_owned_payload_schema_t *this_, const zext_proto_file_t *files,
    size_t file_count, z_owned_string_t *refusal);
typedef const zext_loaned_payload_schema_t *(
    ZEXT_CALL *zext_pfn_payload_schema_loan_t)(
    const zext_owned_payload_schema_t *this_);
typedef zext_moved_payload_schema_t *(
    ZEXT_CALL *zext_pfn_payload_schema_move_t)(
    zext_owned_payload_schema_t *this_);
typedef void (ZEXT_CALL *zext_pfn_payload_schema_drop_t)(
    zext_moved_payload_schema_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_payload_schema_null_t)(
    zext_owned_payload_schema_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_payload_schema_check_t)(
    const zext_owned_payload_schema_t *this_);
typedef void (ZEXT_CALL *zext_pfn_message_payload_options_default_t)(
    zext_message_payload_options_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_storage_size_t)(
    size_t fields, size_t bytes, size_t *out);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_new_in_t)(
    zext_owned_message_payload_t *this_, void *storage, size_t len,
    const zext_loaned_message_catalog_t *catalog, size_t index,
    const zext_loaned_payload_schema_t *schema, const char *message,
    const zext_message_payload_options_t *options, z_owned_string_t *refusal);
typedef const char *(ZEXT_CALL *zext_pfn_message_payload_get_key_expr_t)(
    const zext_loaned_message_payload_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_set_int_t)(
    zext_loaned_message_payload_t *this_, const char *path, int64_t value,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_set_uint_t)(
    zext_loaned_message_payload_t *this_, const char *path, uint64_t value,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_set_double_t)(
    zext_loaned_message_payload_t *this_, const char *path, double value,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_set_bool_t)(
    zext_loaned_message_payload_t *this_, const char *path, bool value,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_set_string_t)(
    zext_loaned_message_payload_t *this_, const char *path, const char *value,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_set_bytes_t)(
    zext_loaned_message_payload_t *this_, const char *path, const uint8_t *data,
    size_t len, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_get_int_t)(
    const zext_loaned_message_payload_t *this_, const char *path, int64_t *out,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_get_uint_t)(
    const zext_loaned_message_payload_t *this_, const char *path,
    uint64_t *out, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_get_double_t)(
    const zext_loaned_message_payload_t *this_, const char *path, double *out,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_get_bool_t)(
    const zext_loaned_message_payload_t *this_, const char *path, bool *out,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_get_string_t)(
    const zext_loaned_message_payload_t *this_, const char *path, char *out,
    size_t capacity, size_t *len, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_get_bytes_t)(
    const zext_loaned_message_payload_t *this_, const char *path, uint8_t *out,
    size_t capacity, size_t *len, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_get_count_t)(
    const zext_loaned_message_payload_t *this_, const char *path, size_t *out,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_clear_t)(
    zext_loaned_message_payload_t *this_, const char *path,
    z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_reset_t)(
    zext_loaned_message_payload_t *this_);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_encode_t)(
    const zext_loaned_message_payload_t *this_, uint8_t *out, size_t capacity,
    size_t *written, z_owned_string_t *refusal);
typedef z_result_t (ZEXT_CALL *zext_pfn_message_payload_decode_t)(
    zext_loaned_message_payload_t *this_, const uint8_t *bytes, size_t len,
    z_owned_string_t *refusal);
typedef const zext_loaned_message_payload_t *(
    ZEXT_CALL *zext_pfn_message_payload_loan_t)(
    const zext_owned_message_payload_t *this_);
typedef zext_loaned_message_payload_t *(
    ZEXT_CALL *zext_pfn_message_payload_loan_mut_t)(
    zext_owned_message_payload_t *this_);
typedef zext_moved_message_payload_t *(
    ZEXT_CALL *zext_pfn_message_payload_move_t)(
    zext_owned_message_payload_t *this_);
typedef void (ZEXT_CALL *zext_pfn_message_payload_drop_t)(
    zext_moved_message_payload_t *this_);
typedef void (ZEXT_CALL *zext_pfn_internal_message_payload_null_t)(
    zext_owned_message_payload_t *this_);
typedef bool (ZEXT_CALL *zext_pfn_internal_message_payload_check_t)(
    const zext_owned_message_payload_t *this_);

#ifdef __cplusplus
}
#endif

#endif /* INCLUDE_ZEXT_PAYLOAD_H */
