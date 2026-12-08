<!-- source-sha256: 16d581c50c2519c8fb4a9065248822a97f5d4b12de788241859f49882e73f3be -->
# 멀티캐스트 그룹 참여

멀티캐스트 그룹의 모든 구성원은 Join 에 배치 크기 하나를 밝히며, zenoh-pico 와 zenohd 는 Join 이 다른 크기를
밝히는 구성원을 받지 않습니다. 이 라이브러리의 세션은 2,048 바이트를 밝힙니다. 이는 `config.h` 의
`Z_BATCH_MULTICAST_SIZE` 이자 CMake 기본값으로 빌드한 zenoh-pico 의 값이므로, 그런 프로그램들의 그룹에는
열자마자 참여합니다. zenohd 의 그룹은 `transport/link/tx/batch_size` 와 8,192 중 작은 값을 밝히는데 기본값에서는
8,192 이고, `make` 로 빌드한 zenoh-pico 도 8,192 를 밝힙니다. 그런 그룹에 참여하려면 세션이 `z_open` 전에 같은
값을 밝히며, 그 상한은 `build-statement.json` 에 있는 이 빌드의 `PICO_MULTICAST_BATCH_BYTES` 값(8,192)입니다:

```c
zp_config_insert(z_config_loan_mut(&config), ZEXT_CONFIG_LIMITS_KEY,
                 "PICO_MULTICAST_BATCH_BYTES=8192");
```

그룹 구성원과 다른 배치를 밝힌 세션은 구성원에게 들리지 않고, 구성원의 말도 듣지 못합니다.
