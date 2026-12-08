<!-- source-sha256: 5df7d41588636452289dd51606443a7743cb4a9977b774ced710861946af8859 -->
# 확장 API

각 확장 함수가 하는 일, 그 확장 함수를 가져오는 기능, 그리고 확장 함수가 돌려주는 결과 코드입니다.

## 기능별 확장 함수

모든 확장 함수는 인자, 결과, 거부와 함께 `zext.h` 에 선언되어 있습니다. 이 빌드에 없는 기능의 확장 함수도 거기 선언되어
있으며 링크되지 않습니다. 이 빌드의 기능은 `RELEASE-NOTES.md` 와 `build-statement.json` 에 나열됩니다.
확장 함수는 다음과 같습니다:

| 기능 | 확장 함수 | 하는 일 |
|---|---|---|
| app-transport | `zext_transport_*`, `zext_config_set_transport` | 시스템 소켓 대신 프로그램이 공급하는 네트워크 스택 |
| config-document | `zext_config_apply_document`, `zext_config_apply_file` | config 에 텍스트나 파일로 건네는 구성 문서: 모드, 엔드포인트, 스카우팅, 그리고 세션이 열릴 때 쓰는 프로필, 정책, 한도를 실행 시에 선택 |
| e2e-sender | `zext_e2e_sender_*` | 메시지의 종단 간 보호: 프로필에 따라 만든 프레임, 스트림마다 카운터 |
| e2e-receiver | `zext_e2e_receiver_*` | 보호된 프레임을 받는 쪽의 판정: 프레임마다 판정, 페이로드는 항상 넘김 |
| e2e-sender-demux | `zext_e2e_receiver_new` 의 옵션 | 프레임의 송신자 식별로 키를 삼아 송신자마다 하나씩 두는 판정기 |
| e2e-supervision | `zext_stream_supervisor_*` | 주기 스트림마다 기한, 손실이 생기면 한 번 알림, 오류 카운트 |
| transfer-sender | `zext_transfer_sender_*` | 한 프레임보다 큰 메시지를 세그먼트로 잘라, 각각 종단 간 송신자의 한 스트림 위 자체 프레임으로 보호하고, 발행자에 put 하거나 프로그램에 넘김 |
| transfer-receiver | `zext_transfer_receiver_*`, `zext_closure_transfer*` | 그런 메시지의 프레임을 판정하고, 프로그램이 빌려준 저장소에서 세그먼트를 조립하며, 끝나거나 버린 전송마다 프로그램에 알림 |
| instance-key | `zext_instance_keyer_*` | 페이로드의 필드에서 읽은 메시지의 인스턴스, 인스턴스마다 마지막 값 |
| message-catalog | `zext_message_catalog_*` | 배포의 메시지를 JSON5 로 한 번 선언하고, 그로부터 송신자, 수신자, 감시 행을 만듦 |
| message-payload | `zext_payload_schema_*`, `zext_message_payload_*` | 실행 시에 읽은 `.proto` 파일에 따라 카탈로그 메시지의 페이로드를 필드 경로로 쓰고 읽으며, protobuf 바이트를 인코딩하고 디코딩 |
| replay-cache | `zext_replay_publisher_*`, `zext_replay_subscriber_*` | 각 발행자가 마지막으로 보낸 것을 나중에 온 구독자에게 다시 재생 |
| replay-cache | `zext_declare_declaration_listener`, `zext_declaration_listener_*` | 세션의 피어가 하고 거두는 선언을 프로그램에 알림 |
| shared-key-ids | `zext_config_set_key_ids`, `zext_config_set_key_wire_form` | 배포의 모든 노드가 공유하는 키 id, 선언 없이 바로 사용 |
| switch-doors | `zext_link_set_from_slots`; `zext_declare_publisher`, `zext_declare_subscriber`, `zext_declare_queryable`, `zext_liveliness_declare_token`, `zext_liveliness_declare_subscriber`, `zext_declare_querier`, `zext_get`, `zext_put` 옵션의 `links` 멤버 | 세션 링크의 집합으로 제한한 엔티티, get, put. 각각 업스트림 호출에 옵션 구조체 인자 하나를 추가함. config 가 `entity-link-restriction` 을 켜기 전에는(`zext_config_set_policy`) `ZEXT_ERR_POLICY_OFF` 로 거부 |
| keyexpr-on-links | `zext_declare_keyexpr`, `zext_keyexpr_get_link_set` | 링크 집합 뒤의 노드에만 선언하는 키 표현식, 그리고 선언된 키가 알려진 집합을 다시 읽기; switch-doors 와 함께 |
| matching-links | `zext_publisher_get_matching_links`, `zext_querier_get_matching_links` | 발행자나 querier 의 키가 링크별로 어디서 매칭되고 라우팅되는지 |
| link-set-reads | `zext_publisher_get_link_set`, `zext_subscriber_get_link_set`, `zext_queryable_get_link_set`, `zext_querier_get_link_set`, `zext_liveliness_token_get_link_set` | 각 엔티티가 선언된 집합을 다시 읽기; switch-doors 와 함께 |
| entity-link-table | `zext_config_set_entity_links` | 집합 없이 선언된 엔티티에게 키가 자기 키를 포함하는 첫 행의 집합을 주는 config 의 행 표. 프로그램이 빌려주거나 config 문서가 밝힘(`zext/entity-links`); switch-doors 와 함께 |
| publish-retry | `zext_put`, `zext_delete`, `zext_publisher_put`, `zext_publisher_delete` 옵션의 `retry` 멤버 | 세션이나 선언된 발행자를 통한 put 과 delete 를, 여유가 없는 링크에 대해 상한 있는 재시도와 함께. config 가 `publisher-admission-retry` 를 켜기 전에는(`zext_config_set_policy`) `ZEXT_ERR_POLICY_OFF` 로, put 이 큐보다 긴 조각 사슬인 링크에서는 `ZEXT_ERR_UNSUPPORTED` 로 거부 |
| key-set-closed | `zext_config_set_key_set` | 프로그램이 config 로 여는 세션에 깔아 두는 닫힌 키 집합: `key-set` 정책이 `closed` 로 정해진 세션은 피어의 메시지, 피어가 선언하는 키, 응답, 로컬 선언을 집합이 허용하는 만큼만 받으며, 집합 밖의 선언은 `ZEXT_ERR_KEY_OUTSIDE_SET` 으로, 집합이 그 키에 선언하지 않은 역할의 선언은 `ZEXT_ERR_KEY_ROLE_UNDECLARED` 로 거부 |
| token-state | `zext_liveliness_token_get_state` | liveliness 토큰이 쓸 수 있는 링크의 피어에게 어떤 상태인지: 대기, 여는 중, 활성, 닫힘, 그리고 토큰을 보유한 링크를 `zext_link_set_t` 의 슬롯으로 |
| conformance-digest | `zext_conformance_digest` | 이 빌드 구성의 다이제스트, `build-statement.json` 의 `digest` 와 같음 |
| capability-query | `zext_capability_present` | 이 빌드에 기능이 있는지를 안정 id 로 확인(`ZEXT_CAP_*`, 모든 빌드에 선언) |
| config-policy | `zext_config_set_policy`, `zext_config_set_profile` | config 가 여는 세션의 정책 하나나 프로필을 코드에서 밝힘 |
| device-requires | `zext_config_get_device_requires` | config 를 열 때 운영체제에 요구할 것 |
| time-base | `zext_time_base_*`, `zext_config_set_time_base` | 시스템 시계 대신 프로그램이 공급하는 시간. 그것을 이름으로 댄 config 로 연 세션의 타이머가 그 위에서 돌며, 시뮬레이션 속 세션용 |
| (모든 빌드) | `zext_session_redeclare` | 선언을 다시 보냄 |
| get-to-peer | `zext_get` 옵션의 `destination` 멤버 | 한 노드를 향한 get |
| (모든 빌드) | `zext_version_info` | 프로그램이 실행되는 라이브러리: ABI 주 버전과 리비전, 타입 배치를 정하는 스위치, 엔진. 프로그램이 컴파일된 값(`ZEXT_ABI_MAJOR`, `ZEXT_ABI_REVISION`, `ZEXT_LAYOUT`)과 비교 |
| (다중 스레드 빌드) | `zext_session_step` | 읽기 작업 없이 연 세션을 프로그램 자신의 주기에 한 걸음 진행시키고, 남은 것을 알림: 다음 기한, 열린 링크, 보내지 못한 것 |
| (다중 스레드 빌드) | `zext_config_set_drive` | 애플리케이션이 진행시키는 세션: 읽기 작업 없음, 프로그램 전송으로 가는 모든 호출은 세션을 연 스레드에서, 아무것도 기다리지 않는 open |

여러 기능의 멤버를 담은 옵션을 받는 확장 함수(`zext_put`, `zext_delete`, `zext_publisher_put`,
`zext_publisher_delete`, `zext_declare_publisher`, `zext_get`)은 그 기능 중 하나라도 있는 빌드에 있으며,
이 빌드에 없는 기능의 멤버를 설정하면 `ZEXT_ERR_UNSUPPORTED` 를 돌려줍니다.

## 결과 코드

각 확장 함수는 zenoh-pico 의 결과 코드와, 그 범위 밖에 있으며 `zext/errors.h` 에 각각 이름이 붙은 라이브러리 고유의
코드를 돌려줍니다: `ZEXT_ERR_POLICY_OFF`(-9)는 빌드의 정책이 허용하지 않는 호출, `ZEXT_ERR_UNSUPPORTED`(-10)은
이 엔진이나 빌드가 하지 않는 호출, `ZEXT_ERR_NOT_FOUND`(-11)는 아무것도 찾지 못한 조회입니다.
`zext_session_step` 은 세션의 읽기 작업이 실행되는 동안 `ZEXT_ERR_READ_TASK_RUNS`(-18)를, 애플리케이션이
진행시키는 세션은 읽기 작업 시작에 `ZEXT_ERR_APP_DRIVEN`(-19)를, 진행 스레드 밖에서 한 step 이나 close 에
`ZEXT_ERR_NOT_DRIVE_THREAD`(-20)를, step 이나 전송 호출 안에서 한 step 에 `ZEXT_ERR_STEP_REENTERED`(-21)를
돌려줍니다. `z_open` 은 노드 자신의 주소에서 zid 를 끌어내야 하는데 주소가 밝혀지지 않았을 때
`ZEXT_ERR_NO_OWNED_ADDRESS`(-22)를 돌려줍니다([zext 멤버](runtime-config.md#the-zext-member)). 닫힌 키
집합이 거부하는 선언은 `ZEXT_ERR_KEY_OUTSIDE_SET`(-33) 또는 `ZEXT_ERR_KEY_ROLE_UNDECLARED`(-34)를 돌려줍니다.
읽은 텍스트(프로필, 카탈로그)를 거부하는 확장 함수는 건네받은 `z_owned_string_t` 에 이유를 쓰며, 프로그램이 그것을
해제합니다. 메시지 페이로드 확장 함수는 거부한 호출에 `ZEXT_ERR_PAYLOAD_PATH`(-41), `_TYPE`(-42), `_RANGE`(-43),
`_ABSENT`(-44), `_WIRE`(-45)를 돌려주고, 각자 마지막 인자로 받는 `z_owned_string_t *refusal` 에 그 문장을
씁니다(NULL 이면 쓰지 않음).
