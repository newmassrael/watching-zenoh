/*
 * SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
 * SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
 *
 * zext/revision.h -- the numbers of this library's ABI: its major, its
 * revision and the id of each capability, whose meaning zext/version.h
 * states.
 *
 * GENERATED from the register of the ABI; do not edit. The landing of
 * each change numbers it.
 *
 * Part of zext.h, whose opening comment states the rules every declaration
 * here follows; a program includes zext.h after zenoh-pico.h.
 */

#ifndef INCLUDE_ZEXT_REVISION_H
#define INCLUDE_ZEXT_REVISION_H

/* The ABI major and the revision of this header, whose meaning
 * zext/version.h states (THE VERSION). */
#define ZEXT_ABI_MAJOR 1
#define ZEXT_ABI_REVISION 68

/* The retired capability ids, each with the revision that retired it:
 *   15  advanced-miss-self-retract, revision 52
 *   79  tx-probe, revision 18
 *   83  tx-stream-owed, revision 18 */

/* The id of each capability not retired, the one zext_capability_present
 * takes (zext/version.h). */
#define ZEXT_CAP_LINK_UDP ((zext_capability_t)1)
#define ZEXT_CAP_SCOUT ((zext_capability_t)2)
#define ZEXT_CAP_PEER ((zext_capability_t)3)
#define ZEXT_CAP_MULTICAST_TRANSPORT ((zext_capability_t)4)
#define ZEXT_CAP_MULTICAST_DECLARATIONS ((zext_capability_t)5)
#define ZEXT_CAP_RAWETH_TRANSPORT ((zext_capability_t)6)
#define ZEXT_CAP_QUERY ((zext_capability_t)7)
#define ZEXT_CAP_QUERYABLE ((zext_capability_t)8)
#define ZEXT_CAP_LIVELINESS ((zext_capability_t)9)
#define ZEXT_CAP_LIVELINESS_GET ((zext_capability_t)10)
#define ZEXT_CAP_ADVANCED ((zext_capability_t)11)
#define ZEXT_CAP_ADVANCED_SOURCE_RETENTION ((zext_capability_t)12)
#define ZEXT_CAP_ADVANCED_NODE_CLOCK ((zext_capability_t)13)
#define ZEXT_CAP_ADVANCED_TIME_GRAMMAR ((zext_capability_t)14)
#define ZEXT_CAP_SCOUT_GROUP_SOCKET ((zext_capability_t)16)
#define ZEXT_CAP_SCOUT_RX_VERDICTS ((zext_capability_t)17)
#define ZEXT_CAP_CLOCK_SOURCE ((zext_capability_t)18)
#define ZEXT_CAP_EVENT_RING ((zext_capability_t)19)
#define ZEXT_CAP_SUPERVISION ((zext_capability_t)20)
#define ZEXT_CAP_RESOURCE_SNAPSHOT ((zext_capability_t)21)
#define ZEXT_CAP_SESSION_MEMORY ((zext_capability_t)22)
#define ZEXT_CAP_DECLARATIONS_SYNCED_EVENT ((zext_capability_t)23)
#define ZEXT_CAP_REMOTE_DECLARATION_WATCH ((zext_capability_t)24)
#define ZEXT_CAP_GOSSIP ((zext_capability_t)25)
#define ZEXT_CAP_UNSTABLE_API ((zext_capability_t)26)
#define ZEXT_CAP_CONNECTIVITY ((zext_capability_t)27)
#define ZEXT_CAP_LINK_EVENT_CAUSE ((zext_capability_t)28)
#define ZEXT_CAP_LINK_FACTS ((zext_capability_t)29)
#define ZEXT_CAP_ADMIN_SPACE ((zext_capability_t)30)
#define ZEXT_CAP_LOCAL_SUBSCRIBER ((zext_capability_t)31)
#define ZEXT_CAP_LOCAL_QUERYABLE ((zext_capability_t)32)
#define ZEXT_CAP_MULTI_THREAD ((zext_capability_t)33)
#define ZEXT_CAP_SESSION_STEP ((zext_capability_t)34)
#define ZEXT_CAP_CONFIG_DRIVE ((zext_capability_t)35)
#define ZEXT_CAP_REDECLARE ((zext_capability_t)36)
#define ZEXT_CAP_TRANSMIT_HOLD ((zext_capability_t)37)
#define ZEXT_CAP_OPEN_DECLARED ((zext_capability_t)38)
#define ZEXT_CAP_LINK_PEER ((zext_capability_t)39)
#define ZEXT_CAP_GET_TO_PEER ((zext_capability_t)40)
#define ZEXT_CAP_GET_OPTIONS ((zext_capability_t)41)
#define ZEXT_CAP_CALLBACKS_REFUSED ((zext_capability_t)42)
#define ZEXT_CAP_LOCALITY_CHECK ((zext_capability_t)43)
#define ZEXT_CAP_ENCODING_PARTS ((zext_capability_t)44)
#define ZEXT_CAP_PUBLICATION_OPTIONS ((zext_capability_t)45)
#define ZEXT_CAP_PUBLISHER_SETTINGS ((zext_capability_t)46)
#define ZEXT_CAP_LINK_TLS ((zext_capability_t)47)
#define ZEXT_CAP_TLS_MBEDTLS ((zext_capability_t)48)
#define ZEXT_CAP_E2E_SENDER ((zext_capability_t)49)
#define ZEXT_CAP_E2E_RECEIVER ((zext_capability_t)50)
#define ZEXT_CAP_E2E_SENDER_DEMUX ((zext_capability_t)51)
#define ZEXT_CAP_INSTANCE_KEY ((zext_capability_t)52)
#define ZEXT_CAP_SEGMENT_SENDER ((zext_capability_t)53)
#define ZEXT_CAP_E2E_SUPERVISION ((zext_capability_t)54)
#define ZEXT_CAP_REPLAY_CACHE ((zext_capability_t)55)
#define ZEXT_CAP_MESSAGE_CATALOG ((zext_capability_t)56)
#define ZEXT_CAP_MESSAGE_PAYLOAD ((zext_capability_t)57)
#define ZEXT_CAP_PROTO_TEXT ((zext_capability_t)58)
#define ZEXT_CAP_APP_TRANSPORT ((zext_capability_t)59)
#define ZEXT_CAP_TIME_BASE ((zext_capability_t)60)
#define ZEXT_CAP_OBJECT_POOL ((zext_capability_t)61)
#define ZEXT_CAP_OBJECT_POOL_REGION ((zext_capability_t)62)
#define ZEXT_CAP_PLACED_CHANNELS ((zext_capability_t)63)
#define ZEXT_CAP_SHARED_KEY_IDS ((zext_capability_t)64)
#define ZEXT_CAP_LINK_SETTINGS ((zext_capability_t)65)
#define ZEXT_CAP_SWITCH_DOORS ((zext_capability_t)66)
#define ZEXT_CAP_PUBLISH_RETRY ((zext_capability_t)67)
#define ZEXT_CAP_KEYEXPR_ON_LINKS ((zext_capability_t)68)
#define ZEXT_CAP_MATCHING_LINKS ((zext_capability_t)69)
#define ZEXT_CAP_LINK_SET_READS ((zext_capability_t)70)
#define ZEXT_CAP_ENTITY_LINK_TABLE ((zext_capability_t)71)
#define ZEXT_CAP_TOKEN_STATE ((zext_capability_t)72)
#define ZEXT_CAP_KEY_SET_CLOSED ((zext_capability_t)73)
#define ZEXT_CAP_CONFIG_POLICY ((zext_capability_t)74)
#define ZEXT_CAP_CONFORMANCE_DIGEST ((zext_capability_t)75)
#define ZEXT_CAP_CAPABILITY_QUERY ((zext_capability_t)76)
#define ZEXT_CAP_CONFIG_DOCUMENT ((zext_capability_t)77)
#define ZEXT_CAP_DEVICE_REQUIRES ((zext_capability_t)78)
#define ZEXT_CAP_TX_EXPIRY_RUN ((zext_capability_t)80)
#define ZEXT_CAP_TX_FRAGMENT_CREDIT ((zext_capability_t)81)
#define ZEXT_CAP_TX_HELD_WAIT ((zext_capability_t)82)
#define ZEXT_CAP_DIAL_IN_FLIGHT ((zext_capability_t)84)
#define ZEXT_CAP_DIAL_ADDRESS_READER ((zext_capability_t)85)
#define ZEXT_CAP_CONFIG_LIMITS ((zext_capability_t)86)
#define ZEXT_CAP_INTEREST_FUTURE ((zext_capability_t)87)
#define ZEXT_CAP_INTEREST_ANSWER ((zext_capability_t)88)
#define ZEXT_CAP_MULTICAST_LOCATOR_KEYS ((zext_capability_t)89)
#define ZEXT_CAP_QUERY_REPLIES_WITH_FINAL ((zext_capability_t)90)
#define ZEXT_CAP_MULTICAST_SEND_HOLD ((zext_capability_t)91)
#define ZEXT_CAP_UDP_LISTEN ((zext_capability_t)92)
#define ZEXT_CAP_LINK_ADMISSION ((zext_capability_t)93)
#define ZEXT_CAP_ACCEPT_COOKIE ((zext_capability_t)94)
#define ZEXT_CAP_FACE_SEND_PLACES ((zext_capability_t)95)
#define ZEXT_CAP_HANDSHAKE_REGIONS ((zext_capability_t)96)
#define ZEXT_CAP_EXT_BODY_RULES ((zext_capability_t)97)
#define ZEXT_CAP_OUTBOUND_KEY_CANON ((zext_capability_t)98)
#define ZEXT_CAP_SCOUTING_EXT_READ_PAST ((zext_capability_t)99)
#define ZEXT_CAP_ADVANCED_NUMBER_AFTER_TIME ((zext_capability_t)100)
#define ZEXT_CAP_ADVANCED_PERIODIC_AT_DECLARE ((zext_capability_t)101)
#define ZEXT_CAP_MULTICAST_BESIDE_UNICAST ((zext_capability_t)102)
#define ZEXT_CAP_DECLARATION_REFUSAL_EXCLUDES ((zext_capability_t)103)
#define ZEXT_CAP_TESTING_DOORS ((zext_capability_t)104)
#define ZEXT_CAP_TRANSFER_SENDER ((zext_capability_t)105)
#define ZEXT_CAP_TRANSFER_RECEIVER ((zext_capability_t)106)
#define ZEXT_CAP_CONCURRENT_READS ((zext_capability_t)107)
#define ZEXT_CAP_LEASE_EXPIRY_CLOSE ((zext_capability_t)108)
#define ZEXT_CAP_REASSEMBLY_ROUTER ((zext_capability_t)109)
#define ZEXT_CAP_PANIC_REPORT_FORMATTED ((zext_capability_t)110)
#define ZEXT_CAP_LISTEN_IN_BACKGROUND ((zext_capability_t)111)
#define ZEXT_CAP_ACCEPT_PENDING_CLOSE ((zext_capability_t)112)
#define ZEXT_CAP_GROUP_SHARED_PORT ((zext_capability_t)113)
#define ZEXT_CAP_LOG_SINK ((zext_capability_t)114)
#define ZEXT_CAP_LOCALITY_OPTIONS_SUB ((zext_capability_t)115)
#define ZEXT_CAP_LOCALITY_OPTIONS_QUERY ((zext_capability_t)116)
#define ZEXT_CAP_CONFIG_E2E ((zext_capability_t)117)
#define ZEXT_CAP_SESSION_GROUPS ((zext_capability_t)118)
#define ZEXT_CAP_TLS_MATERIAL_AT_LINK ((zext_capability_t)119)
#define ZEXT_CAP_TLS_EMPTY_ROOTS_REFUSED ((zext_capability_t)120)
#define ZEXT_CAP_LINK_ACCESSORS ((zext_capability_t)121)
#define ZEXT_CAP_SERIALIZE_QUOTA ((zext_capability_t)122)
#define ZEXT_CAP_INTERFACE_LIST_NO_HEAP ((zext_capability_t)123)
#define ZEXT_CAP_LINK_REPORT ((zext_capability_t)124)
#define ZEXT_CAP_SCOUT_STORAGE ((zext_capability_t)125)
#define ZEXT_CAP_LINK_TCP ((zext_capability_t)126)
#define ZEXT_CAP_PEER_SLOTS ((zext_capability_t)127)
#define ZEXT_CAP_QUERY_REQUEST_ID ((zext_capability_t)128)
#define ZEXT_CAP_CONFIG_PLAN ((zext_capability_t)129)
#define ZEXT_CAP_HANDSHAKE_SIEVE ((zext_capability_t)130)
#define ZEXT_CAP_MEMORY_PROVIDER ((zext_capability_t)131)
#define ZEXT_CAP_KEY_WIRE_FORMS ((zext_capability_t)132)
#define ZEXT_CAP_KEYEXPR_DECLARE_ON_USE ((zext_capability_t)133)
#define ZEXT_CAP_TRANSFER_ENDPOINT ((zext_capability_t)134)
#define ZEXT_CAP_PUBLISHER_METADATA ((zext_capability_t)135)

#endif /* INCLUDE_ZEXT_REVISION_H */
