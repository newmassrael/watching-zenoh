<!-- source-sha256: f1a116a946c5ca967d52813b0bf8884916c9f5fed296e8e0ffb26e9944d2a94c -->
# 프로그램이 실행되는 라이브러리 확인

한 리비전의 라이브러리로 빌드한 프로그램이 실행 시에 어느 라이브러리 위에서 실행되는지 아는 방법입니다.

## 두 숫자

프로그램이 보는 라이브러리의 숫자는 둘입니다: 라이브러리 파일 이름을 정하는 `ZEXT_ABI_MAJOR`, 그리고
라이브러리 고유 표면에 무언가 더해지거나 바뀔 때마다 움직이는 `ZEXT_ABI_REVISION` 입니다. 확장 함수, 멤버, 상수는
자기가 들어온 리비전("since revision N")을 밝히므로, 그것이 필요한 프로그램은 컴파일 시에 숫자 하나를
검사합니다:

```c
#if ZEXT_ABI_REVISION >= 11
/* zext_version_info 가 선언되어 있음 */
#endif
```

[리비전 이력](revisions.md)은 각 리비전이 무엇을 더하거나 바꿨는지 말하고, [기능 목록](capabilities.md)은
모든 기능을 안정 id 로 나열합니다.

## 실행 시

`zext_version_info` 는 실행 중인 프로그램에게 어느 라이브러리 위에서 실행되는지 알려 줍니다: ABI 주 버전과
리비전, 타입 배치를 정하는 스위치, 엔진이며, 프로그램이 컴파일된 값(`ZEXT_ABI_MAJOR`,
`ZEXT_ABI_REVISION`, `ZEXT_LAYOUT`)과 비교합니다. 참조의 `zext_version_info` 주석은 프로그램이 세션을 열기
전에 하는 검사를 보여 줍니다. 라이브러리에 기능이 있는지는 `zext_capability_present` 로 안정 id
(`ZEXT_CAP_*`, 모든 빌드에 선언)를 대어 묻습니다.
