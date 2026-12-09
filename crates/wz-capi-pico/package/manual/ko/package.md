<!-- source-sha256: b619e4a39f11a3ef6a4375d61816468fe196f8341e26e0c76324b997b5ab08ce -->
# 패키지

패키지의 각 파일이 무엇인지, 그리고 프로그램이 어느 패키지를 쓰는지: Windows 의 한 비트 폭과 다중 스레드와 단일 스레드 중 한
빌드입니다.

## 비트 폭

라이브러리는 Windows 의 한 비트 폭용으로 만들어지며, 패키지 이름(`windows-x64` 또는 `windows-x86`)과
`manifest.json` 의 `target`(`x86_64-pc-windows-msvc` 또는 `i686-pc-windows-msvc`)이 모두 그것을
밝힙니다. 64비트 프로그램은 x64 패키지를, 32비트 프로그램은 x86 패키지를 링크하며, 프로그램은 다른 폭의
라이브러리를 적재할 수 없습니다. 한 프로필의 패키지들은 같은 커밋에서 만들어지고 같은 헤더를 담습니다.

## 다중 스레드 빌드와 단일 스레드 빌드

라이브러리는 zenoh-pico 의 다중 스레드 빌드와 단일 스레드 빌드 각각으로 만들어지며, 각각 자기 프로필을 이름에 담은 별도
패키지로 나옵니다: 다중 스레드 빌드인 `host-peer-ext-admin`, 단일 스레드 빌드인
`host-peer-ext-admin-st`([스레드와 콜백](threads.md)). 두 빌드는 프로그램이 할당하는 타입의 크기가
다르므로, 프로그램은 자신이 컴파일한 헤더와 같은 빌드의 패키지를 링크해야 하며, 다른 빌드의 라이브러리를
쓰면 프로그램이 자기 메모리를 잘못 읽게 됩니다. 두 빌드의 파일 이름은 같습니다. 패키지가 어느 빌드인지는
`build-statement.json` 이 밝히고, 패키징 스크립트의 `--verify` 가 패키지의 `config.h` 와 라이브러리를
패키지가 밝힌 빌드에 맞춰 검사합니다.
<!-- arm: multi-threaded -->

이 패키지는 다중 스레드 빌드(`host-peer-ext-admin`)입니다.
<!-- arm: end -->
<!-- arm: single-threaded -->

이 패키지는 단일 스레드 빌드(`host-peer-ext-admin-st`)입니다.
<!-- arm: end -->

## 파일

| 경로 | 무엇인가 |
|---|---|
| `release/bin/wz_capi_pico-1.dll` | 최적화된 라이브러리 |
| `release/lib/wz_capi_pico.lib` | 프로그램이 링크하는 가져오기 라이브러리 |
| `include/zenoh-pico.h`, `include/zenoh-pico/` | zenoh-pico 자체 헤더와 이 라이브러리 빌드의 `config.h` |
| `include/zext.h` | 확장 API 선언 |
| `include/zext/` | `zext.h` 가 포함하는 헤더, 확장 API 의 영역마다 하나 |
| `include/zext_spi.h` | 라이브러리와 확장 라이브러리 사이의 인터페이스(`zext.h` 는 포함하지 않음) |
| `examples/` | 라이브러리를 쓰는 C 프로그램, 각각 스스로 검사하는 완결된 교환 |
| `config/` | 메시지 카탈로그 예시, 카탈로그와 실행 시 구성의 스키마 |
| `build-statement.json` | 이 빌드가 무엇인지: 모든 기능의 포함 여부, 모든 한도와 정책 값 |
| `RELEASE-NOTES.md` | 이 릴리스가 담은 것과 이 빌드의 사실 |
| `manual.html` | 이 설명서 |
| `README.md` 가 이름을 대는 라이선스 파일 | 라이브러리의 라이선스 |
| `THIRD-PARTY-NOTICES.md`, `licenses/` | 라이브러리가 링크하는 패키지와 그 라이선스 전문 |
| `manifest.json` | 패키지의 다른 모든 파일의 크기와 SHA-256 |

패키지에는 라이브러리의 릴리스 빌드만 들어 있습니다. Visual Studio 의 Debug 구성으로 빌드한 프로그램도
Release 프로그램과 똑같이 이 라이브러리를 링크하고 실행합니다. 라이브러리는 Visual Studio 의 C 런타임을
링크하지 않으므로, 프로그램 자신의 런타임이 디버그든 아니든 라이브러리의 런타임과 겹치지 않습니다.
디버거는 라이브러리의 심볼(`.pdb`)을 읽으며, 심볼은 패키지와 따로 그것을 만든 빌드와 함께 보관됩니다.

## Rust 표준 라이브러리 없이

라이브러리는 Rust 표준 라이브러리 없이 빌드되며, 이것이 유일한 빌드 방식이자 릴리스가 담는
라이브러리입니다. 패키지 이름의 `-nostd` 와 `manifest.json` 의 `stdlib` 값 `nostd` 가 그것을 밝힙니다.
시스템 자체 호출(Winsock, Win32 잠금, 스레드, 시계, 시스템 난수 생성기) 위에서 빌드되고, 메모리는 프로세스
힙에서 받으며, 되감기(unwind)를 하지 않으므로 라이브러리 안의 패닉은 프로세스를 끝냅니다.
