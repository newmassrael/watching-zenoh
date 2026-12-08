<!-- source-sha256: 0f1ce53a5dcc02ca89de9b3ba5fcd3f4007a56d2aa0bb15cbc7c6dbd4b59492a -->
# 라이브러리 한 개 또는 두 개

패키지는 두 형태 중 하나이며, 패키지 이름과 `manifest.json` 의 `form` 이 그것을 밝힙니다. 둘 다 같은 소스와
같은 프로필에서 빌드되며, 프로그램은 어느 쪽이든 똑같이 씁니다.

- 단일 라이브러리(`form` `single`): `wz_capi_pico-1.dll` 이 이 설명서가 다루는 모든 것, 즉 zenoh-pico 의
  API, 세션 엔진, 모든 `zext_*` 확장 함수를 담습니다.
- 두 라이브러리(`form` `split`, 패키지 이름에 `-split`): `wz_capi_pico.dll` 은 주 버전 없이 링크 이름을 쓰는
  코어(zenoh-pico 의 API, 엔진, 코어의 확장 함수, 확장 인터페이스 `zext_interface_*`)이고, `zext_pico.dll` 은
  추가 기능의 확장 함수(`zext_e2e_*`, `zext_stream_supervisor_*`, 인스턴스 키, 재생 캐시, 메시지 카탈로그와
  페이로드, `zext_additional_interface`)을 담습니다. 추가 라이브러리는 코어가 필요하며 코어의 C API 로만
  코어를 부릅니다. `release\lib\` 와 `debug\lib\` 에 두 가져오기 라이브러리가 모두 있고, 프로그램은 코어를
  먼저 두어 둘 다 링크합니다:

  ```
  cl /std:c11 /DZENOH_WINDOWS /I include my_program.c release\lib\wz_capi_pico.lib release\lib\zext_pico.lib
  ```

  그리고 두 DLL 을 옆이나 `PATH` 에 두고 실행합니다. 둘 사이에서는: 핸들은 그것을 만들지 않은 라이브러리에
  불투명하고; 각 라이브러리는 자기가 할당한 것을 해제하며(추가 라이브러리의 확장 함수가 쓰는 거부 문자열은 코어의
  것이라 `z_string_drop` 으로 해제하고, 프로그램이 확장 함수에 건넨 저장소는 프로그램의 것으로 남음); C 런타임의
  객체는 두 라이브러리 사이를 건너지 않으며; `zext_additional_interface`(`include/zext.h` 옆
  `include/zext_spi.h` 에 선언)가 추가 라이브러리가 필요로 하는 확장 인터페이스 버전과 코어가 그 버전을 제공하는지를
  알려 줍니다. 인터페이스의 다른 주 버전인 코어 위에서는 추가 라이브러리가 아예 적재되지 않는데, 그 인터페이스
  주 버전의 확장 함수(주 버전 1 이면 `zext_interface_major_1`)을 찾지 못하기 때문입니다.

릴리스는 단일 라이브러리만 담습니다. 분리 형태는 비교용으로 빌드하며, 어떤 릴리스도 담지 않습니다.
