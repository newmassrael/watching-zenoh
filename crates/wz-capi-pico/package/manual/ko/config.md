<!-- source-sha256: 8d1b135dcd2ab9470ee9cbd86e62d7a786ee5bbcc920d516b346f46e9b0a44d0 -->
# 구성

세션은 zenoh-pico 가 구성하는 방식 그대로 구성하며, 라이브러리 고유의 파일이 그 위에 더하는 것을
설명합니다.

## zenoh-pico 의 키

세션은 zenoh-pico 가 구성하는 방식 그대로 구성합니다: `z_config_default` 다음에 zenoh-pico 의
키(`Z_CONFIG_MODE_KEY`, `Z_CONFIG_CONNECT_KEY`, `Z_CONFIG_LISTEN_KEY`, ...)로 `zp_config_insert` 를
부릅니다.

## config 의 파일

라이브러리 고유의 파일은 `config\` 에 있습니다:

- `message-catalog.sample.json5`: 두 노드의 메시지 카탈로그. 보호되고 감시되는 주기 메시지 하나와, 재생
  깊이와 세그먼트 프로필을 가진 이벤트 메시지 하나가 있습니다. 안의 모든 이름과 값은 지어낸 것입니다.
  라이브러리 자체 시험이 읽는 카탈로그이며, 패키지 시험은 함께 담긴 라이브러리의
  `zext_message_catalog_new` 로 그것을 읽습니다. 프로그램은 자기 카탈로그의 텍스트를 그 확장 함수에 넘깁니다.
- `message-catalog.schema.json`: 카탈로그의 형태와 각 거부의 문구.
- `config.schema.json`: 빌드 이후 단계가 정할 수 있는 정책과 한도, 즉 구성 문서의 `zext` 멤버의
  형태([실행 시에 정책과 한도 선택하기](runtime-config.md)). 이 빌드의 값은 `build-statement.json` 에
  있습니다.
