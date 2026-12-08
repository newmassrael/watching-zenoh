<!-- source-sha256: 5b6f6cabfc7504735765dd1b8e034fce687ddd590e5a531693e91ac7daca5974 -->
# 실행 시에 정책과 한도 선택하기

라이브러리 하나가 모든 프로필을 맡습니다. 세션의 정책과 한도는 세션이 열릴 때, `z_open` 전에 config 에
건네는 구성 문서로 고릅니다.

## 예시

```c
z_owned_session_t session;
z_owned_config_t config;
z_config_default(&config);
zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, "tcp/192.0.2.1:7447");
z_result_t rc = zext_config_apply_document(z_config_loan_mut(&config),
    "{ zext: { profile: \"standard\", policies: { \"entity-timestamp-opt-in\": \"on\" } } }");
if (rc != Z_OK) { /* 거부됨: config 는 그대로 */ }
z_open(&session, z_config_move(&config), NULL);
```

## 텍스트나 파일로 건네는 문서

문서는 zenoh-c 프로그램이 여는 zenoh JSON5 문서와 같으므로, 파일 하나로 둘 다 구성합니다. 프로그램은
텍스트를 `zext_config_apply_document` 에, 또는 파일 자체를 `zext_config_apply_file` 에 넘깁니다:

```c
z_config_default(&config);
z_result_t rc = zext_config_apply_file(z_config_loan_mut(&config), "C:\\deploy\\node.json5");
```

경로는 UTF-8 입니다(Windows 의 와이드 API 로 열기 때문에 ASCII 밖의 이름도 그 파일을 엽니다). 상대 경로는
프로세스의 현재 디렉터리를 기준으로 풀리는데, 다른 도구가 시작한 프로그램은 파일과 그 디렉터리를 공유하지
않을 수 있으니 절대 경로를 넘기십시오. 파일 이름은 zenoh 가 JSON5 로 읽는 이름인 `.json5` 나 `.json` 으로
끝나야 하고(zenoh 가 읽는 YAML 파일은 여기서 거부됩니다), 바이트 순서 표시 하나로 시작해도 되며, 크기는 최대
`ZEXT_CONFIG_FILE_MOST_BYTES`(1 MiB)입니다. UTF-8 이 아니거나 그런 파일을 가리키지 않는 경로는
`Z_EINVAL` 을, 읽을 수 없는 파일은 `ZEXT_ERR_SYSTEM_GENERIC` 을, 더 큰 파일은
`ZEXT_ERR_CONFIG_INVALID_VALUE` 를 돌려주며, 그 밖에는 `zext_config_apply_file` 이 그 텍스트에 대해 `zext_config_apply_document` 가 돌려줄 값을
돌려줍니다.

## zenoh 의 멤버

문서의 zenoh 멤버는 확장 함수를 부를 때 `zp_config_insert` 가 쓰는 것처럼 zenoh-pico 의 키에 쓰이므로, 키는 두 함수 중
마지막에 쓴 값을 가집니다. 프로그램이 문서의 값 대신 쓰려는 키는 문서 다음에 insert 하십시오.

| 문서 멤버 | 키 |
|---|---|
| `mode`(`client` 또는 `peer`) | `Z_CONFIG_MODE_KEY` |
| `connect/endpoints`, 각 로케이터가 키에 있던 것을 대신하며 적힌 순서로 접속 | `Z_CONFIG_CONNECT_KEY` |
| `listen/endpoints`(최대 하나) | `Z_CONFIG_LISTEN_KEY` |
| `connect/timeout_ms`, `connect/exit_on_failure` | `Z_CONFIG_CONNECT_TIMEOUT_KEY`, `Z_CONFIG_CONNECT_EXIT_ON_FAILURE_KEY` |
| `listen/timeout_ms`, `listen/exit_on_failure` | `Z_CONFIG_LISTEN_TIMEOUT_KEY`, `Z_CONFIG_LISTEN_EXIT_ON_FAILURE_KEY` |
| `scouting/timeout` | `Z_CONFIG_SCOUTING_TIMEOUT_KEY` |
| `scouting/multicast/enabled`, `scouting/multicast/address` | `Z_CONFIG_MULTICAST_SCOUTING_KEY`, `Z_CONFIG_MULTICAST_LOCATOR_KEY`(`udp/<address>`) |
| `timestamping/enabled` | `Z_CONFIG_ADD_TIMESTAMP_KEY` |

zenoh 가 모드별로 다르게 정할 수 있는 값(`{ router: ..., peer: ..., client: ... }`)은 세션의 모드로 읽습니다:
문서의 모드, 없으면 config 의 모드, 그것도 없으면 `client` 입니다. pico 세션에 대응하는 것이 없는 zenoh
멤버(`routing`, `transport`, `plugins`, ...)는 건너뜁니다. `examples\config_file.json5` 와
`examples\config_file_application.json5`(프로그램의 전송 위의 세션)가 그런 파일의 두 예입니다.

## zext 멤버

두 번째 문서는 첫 문서의 `zext` 멤버가 밝힌 것을 대신합니다. `zext` 의 멤버는 다음과 같으며, 모든 이름과
값은 `config\config.schema.json` 이 나열합니다:

- `profile`: 세션이 출발하는 정책 값의 이름 붙은 묶음. `standard` 는 이 빌드의 기본값과 상관없이 모든
  정책을 업스트림의 동작으로 둡니다. `fixed-keys` 는 `standard` 이되, 노드들이 키 id 사전 하나를 공유하고
  선언을 보내지 않는 배포용입니다: 키는 id 로 가고, 핸드셰이크 쿠키를 되돌려 주지 않는 피어도 열리며, zid 는
  노드 자신의 주소로 시작하고, 쓰기 필터는 아무것도 묻지 않으며, 사전 밖 id 에 대한 질의는 즉시 응답하고,
  재접속은 선언을 차례로 다시 보냅니다. 이것을 이름으로 대는 문서는 그 옆에 키 id 와 `owned-address` 를
  밝힙니다(아래 예시).
- `owned-address`: 노드 자신의 IPv4 주소로, 주소에서 끌어낸 zid 의 앞머리가 됩니다(`zid-derivation`
  `address-ports`). 이 정책 값 아래에서 접속만 하고 zid 도 `owned-address` 도 밝히지 않은 세션은 `z_open` 이
  `ZEXT_ERR_NO_OWNED_ADDRESS` 로 거부합니다.
- `policies`: 정책 id 를 그 값의 id 하나에 대응시킨 것으로, 프로필 위에 얹힙니다.
- `limits`: 세션 한도 id 를 정수나 `"unbounded"` 에 대응시킨 것으로, 빌드의 값 위에 얹힙니다.
- `key-ids`: 배포의 모든 노드가 공유하는 키 id(shared-key-ids 기능).
- `version`: 문서 형식의 버전 `1`. 다른 값을 밝히는 문서는 거부됩니다.
- `transport`: 세션의 링크를 여는 전송. `"system"`(아무것도 밝히지 않았을 때처럼 시스템 소켓)
  또는 `"application"`(프로그램이 config 에 건넨 전송, `zext_config_set_transport`). 문서가
  `"application"` 을 밝혔는데 전송을 건네받지 못한 config 는 `z_open` 이 거부하며, 그 확장 함수가 없는
  라이브러리는 문서를 거부합니다.

### fixed-keys 노드

shared-key-ids 와 config-document 기능이 있는 라이브러리에서, fixed-keys 배포의 접속하는 노드입니다(주소와
키는 지어낸 것입니다):

```c
zp_config_insert(z_config_loan_mut(&config), Z_CONFIG_CONNECT_KEY, "tcp/192.0.2.1:7447");
z_result_t rc = zext_config_apply_document(z_config_loan_mut(&config),
    "{ zext: { profile: \"fixed-keys\", \"owned-address\": \"192.0.2.7\","
    "  \"key-ids\": { dictionary: [ { id: 7, key: \"lab/rig/speed\" } ] } } }");
```

## 정책이 합쳐지는 순서

세션의 정책은 낮은 것부터 합쳐집니다: 이 빌드의 기본값, 프로필(`zext_config_set_profile` 의 것, 없으면
문서의 것), 문서의 `policies`, 그리고 각 `zext_config_set_policy` 문장입니다. 문서를 건네받지 않은 config
는 이 빌드의 기본값으로 엽니다.

## 확장 함수가 거부하는 것

확장 함수는 문서를 건네받을 때 open 이 합칠 방식 그대로 검사하며, 다음에 대해 `ZEXT_ERR_CONFIG_INVALID_VALUE`(-89)를
돌려주고 config 는 이전 상태로 둡니다: JSON5 객체가 아닌 텍스트; 객체가 아니거나, 위에 든 것 밖의 멤버를
이름으로 대거나, 하나를 두 번 대는 `zext` 멤버; 이 빌드에 없는 프로필, 정책, 값, 한도; 이 빌드의 영역이 빼 둔
정책 값; 빌드만 정하는 정책이나 한도; 세션이 아니라 런타임의 한도; 정수도 `"unbounded"` 도 아닌 한도 값;
`key-ids` 의 거부된 부분; zenoh 구성에 없는 이름이나 두 번 밝힌 멤버; `mode` `router`; 세션 모드에 대한
둘 이상의 로케이터; `null` 이 아닌 `id` 나 `namespace`; `auto` 가 아닌 스카우팅 인터페이스. config 의 키에
들어갈 자리가 없는 값은 `ZEXT_ERR_CONFIG_FAILED_INSERT`(-95)를 돌려주며 config 는 역시 그대로입니다. NULL
config 나 텍스트는 `ZEXT_ERR_NULL` 을 돌려줍니다. 코드가 답의 전부이며 확장 함수는 이유를 말하지 않습니다.
`examples\profiles.c` 는 거부되는 문서 네 개를 넘기고 각각이 config 를 그대로 두는지 검사합니다.
