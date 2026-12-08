<!-- source-sha256: c484b977284dffa358829580ba3c46688d8601d62997533c80240021d4ef1dee -->
# 프로그램 빌드

프로그램을 빌드하는 컴파일러, 스위치, 헤더, 그리고 실행 방법입니다.

## 컴파일과 링크

패키지 디렉터리에서, 패키지 비트 폭에 맞는 Visual Studio 명령 프롬프트로 합니다. x64 패키지는 "x64 Native
Tools Command Prompt", x86 패키지는 "x86 Native Tools Command Prompt"(`vcvarsall.bat x64` 또는
`vcvarsall.bat x86`)입니다:

```
cl /std:c11 /DZENOH_WINDOWS /I include my_program.c release\lib\wz_capi_pico.lib
```

- `ZENOH_WINDOWS` 는 zenoh-pico 자체 Windows 빌드처럼 zenoh-pico 의 Windows 플랫폼 헤더를 고릅니다.
- MSVC 의 `cl` 로 컴파일합니다. zenoh-pico 의 Windows 헤더는 인라인 함수 이름으로 `__asm__` 을 쓰는데,
  GNU 모드 컴파일러에서는 이 이름이 키워드입니다. 패키지 자체 시험은 모든 예제를 `cl` 로 컴파일합니다.
- `zext_*` 확장 함수를 부르는 프로그램은 `zenoh-pico.h` 다음에 `zext.h` 를 포함합니다. 포함하지 않는
  프로그램은 zenoh-pico 로 그대로 옮길 수 있습니다.

> 경고: 반드시 이 패키지의 `include\` 로 컴파일하고 다른 zenoh-pico 설치본은 쓰지 마십시오.
> `include\zenoh-pico\config.h` 는 이 라이브러리가 빌드된 스위치(불안정 API, 다중 스레드 여부, 평면과 크기)를
> 밝히며, 이것이 프로그램이 할당하는 모든 타입의 크기를 정합니다. 다른 `config.h` 로 컴파일한 프로그램은
> 다른 크기의 구조체를 할당하고, 라이브러리는 그 끝을 넘어 씁니다.

## 프로그램 실행

`wz_capi_pico-1.dll` 을 프로그램 실행 파일 옆이나 `PATH` 에 둡니다. 라이브러리의 심볼(`.pdb`)은 패키지에
없습니다. 그것을 만든 빌드와 함께 보관되며, 크래시 덤프는 거기서 그 심볼로 읽습니다. 단일 라이브러리는
시스템 자체 DLL 과 Universal C 런타임의 API 세트만 가져오며(Windows 10 부터 Windows 에 포함), Visual Studio
의 DLL(`vcruntime140.dll`)은 가져오지 않으므로 Visual C++ 재배포 패키지 없이 적재됩니다. x86 패키지의
라이브러리는 64비트 Windows 에서 실행되는 32비트 프로그램 안에서 동작합니다.

## 파일 이름의 ABI 주 버전

DLL 파일 이름의 `-1` 은 라이브러리 ABI 의 주 버전입니다. 이 패키지로 빌드한 프로그램은 같은 주 버전이면서
리비전이 패키지의 것과 같거나 더 나중인 라이브러리 위에서 실행됩니다. 다른 주 버전의 라이브러리는 파일 이름이
다르므로 두 라이브러리를 나란히 설치할 수 있고, 프로그램이 엉뚱한 것을 적재하는 일은 없습니다. 가져오기 라이브러리는
주 버전 없는 이름(`wz_capi_pico.lib`)을 유지하고 DLL 의 전체 이름을 기록하므로, 프로그램은 주 버전과
상관없이 같은 방식으로 링크합니다. 프로그램이 어느 라이브러리 위에서 실행되는지 아는 법은
[프로그램이 실행되는 라이브러리 확인](compatibility.md)에 있습니다.
