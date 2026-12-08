<!-- source-sha256: 89372a96286cf43471a4b46df1af796a15b30a17bfaa81e6e0427f622b553c68 -->
# 패키지 검사

패키지나 그 내려받은 파일이 온전한지 검사하는 방법입니다.

## 매니페스트

`manifest.json` 은 다른 모든 파일의 크기와 SHA-256 을 나열합니다. PowerShell 에서
`Get-FileHash -Algorithm SHA256 release\bin\wz_capi_pico-1.dll` 이 비교할 해시를 찍습니다. 패키징 스크립트의
`--verify` 는 풀어 놓은 패키지의 모든 파일을 한 번에 검사하며, 다른 파일, 없는 파일, 매니페스트에 없는
파일을 알려 줍니다.

## 릴리스 내려받기

라이브러리 릴리스(`v<version>` 태그)는 패키지 네 개를 담습니다. 다중 스레드 빌드와 단일 스레드 빌드(이름의 `host-peer-ext-admin`
과 `host-peer-ext-admin-st`) 각각의 x64 와 x86 이며, 각각 Rust 표준 라이브러리 없는 단일 라이브러리(이름의
`-nostd`)입니다. GitHub 릴리스의 자산으로, zip 마다 `.zip.sha256` 이 있고 네 패키지를 이름으로 대는 `SHA256SUMS`
하나가 있습니다. 내려받은 디렉터리에서 `sha256sum -c SHA256SUMS`(또는 zip 의 `Get-FileHash -Algorithm
SHA256` 을 그 줄과 비교)로 내려받은 것이 그 zip 인지 검사합니다.
