<!-- source-sha256: 6b012b382197b87c4ad73093e0bfa7b3ec29f6ed3b49fe1ac76caae75a14690a -->
# 예제

라이브러리를 쓰는 C 프로그램이며, 각각 스스로 검사하는 완결된 교환입니다.

<!-- arm: multi-threaded -->
각 예제는 한 프로세스의 세션들 사이에서, 루프백 위로 또는 `own_transport.c` 와 `pico_app_transport.c` 에서는
프로그램이 구현한 스택 위로 교환하는 C 파일 하나이며, 모든 검사가 맞으면 0 으로 끝납니다. 주석에
`expect-line:` 줄을 밝힌 예제는 각 줄을 출력의 한 줄로 찍고, 패키지 시험은 그 실행을 그 줄에 맞춰 검사합니다.
`pico_app_transport.c` 를 뺀 모든 예제는 같은 디렉터리의 `example_common.h` 를 포함합니다.
[프로그램 빌드](build.md)처럼 빌드하며, 예를 들어
`cl /std:c11 /DZENOH_WINDOWS /I include examples\e2e.c release\lib\wz_capi_pico.lib` 입니다.

| 파일 | 보여 주는 것 |
|---|---|
| `config_file.c` | 파일 하나로 구성한 세션(`zext_config_apply_file`). 경로는 첫 인자(`examples\config_file.json5`), 그 뒤에 프로그램이 넣는 포트, 거부되는 파일 두 개, 그 세션으로 가는 샘플 |
| `profiles.c` | 빌드 기본값에서, 그리고 세션을 열 때 선택한 두 프로필(`zext_config_apply_document`)에서의 발행, 구독, 질의, 그리고 라이브러리가 거부하는 문서 |
| `transports.c` | 시스템 소켓 위의 tcp, udp, 멀티캐스트 그룹. 그룹은 `ZEXT_EXAMPLE_GROUP_IFACE` 가 `#iface=` 형식으로 인터페이스를 댈 때만 참여(Windows 에서는 어댑터의 인터페이스 GUID) |
| `own_transport.c` | 같은 세 가지 전송을 `zext_transport_*` 로 등록한 프로그램 자체 네트워크 스택 위에서: 시스템 것이 아닌 TCP/IP 스택을 끼우는 안내로, 부분 송신, would-block, 비동기 연결과 거부되는 연결 포함 |
| `pico_app_transport.c` | 같은 세 가지 전송을 프로그램이 공급하는 전송 위에서, 부분 송신과 would-block 을 주입해 |
| `batching.c` | 배칭 켜기와 끄기, flush |
| `e2e.c` | 세션을 가로지르는 종단 간 보호: 송신자, 수신자, 그 판정 |
| `supervision.c` | 멈추는 주기 스트림의 감시 |
| `periodic.c` | 실행 API 위의 프로그램 자체 주기 작업 |
| `periodic_step.c` | 읽기 작업 없이 열고 프로그램이 주기마다 진행시키는 세션(`zext_session_step`), 그 타이머는 프로그램이 주기마다 한 주기씩 움직이는 시간 위에서(`zext_time_base_*`) |
| `keyed.c` | 키가 있는 토픽: 한 키 표현식 위 한 메시지의 두 인스턴스를 페이로드 필드로 구분하고 각각의 마지막 값을 둠 |
| `history.c` | 늦게 온 구독자를 위한 이력: 발행자가 보낸 마지막 프레임을 오래된 것부터 재생한 뒤 실시간 것을, 각각 종단 간 수신자가 판정 |
| `redial.c` | 링크를 잃은 클라이언트: 접속했던 노드가 닫히고 새 노드가 같은 포트에서 듣고, 클라이언트가 스스로 다시 접속해 put 과 구독이 새 링크 위에서 이어짐 |
<!-- arm: end -->
<!-- arm: single-threaded -->
예제는 단일 스레드 빌드의 C 파일 하나로, 한 포트 위의 두 프로세스로 실행합니다. 접속하는 단일 스레드
세션은 `z_open` 안에서 다른 프로세스만 줄 수 있는 답을 기다리기 때문입니다. 각 프로세스는 자기 역할의 모든
검사가 맞으면 0 으로 끝나고, 패키지 시험은 두 프로세스를 실행해 둘 다 그렇게 끝나는지 봅니다.
[프로그램 빌드](build.md)처럼 빌드하며, 예를 들어
`cl /std:c11 /DZENOH_WINDOWS /I include examples\pico_coop_single_thread.c release\lib\wz_capi_pico.lib`,
그다음 `pico_coop_single_thread listen <port>` 와 그 옆에서 `pico_coop_single_thread dial <port>` 를 실행합니다.

| 파일 | 보여 주는 것 |
|---|---|
| `pico_coop_single_thread.c` | 구독자와 queryable 을 가진 듣는 세션, 그리고 put 하고 자기 루프에서 세션을 진행시키며(`zp_read`, `zp_send_keep_alive`, `zp_spin_once`) put 이 도착했다는 답이 올 때까지 get 하는 클라이언트 |
<!-- arm: end -->
