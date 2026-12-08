# Joining a multicast group

Every member of a multicast group states one batch size in its Join, and zenoh-pico and zenohd
take no member whose Join states another. A session of this library states 2,048 bytes, the
`Z_BATCH_MULTICAST_SIZE` of its `config.h` and zenoh-pico's when built with its CMake defaults,
so it joins a group of such programs as it opens. A zenohd's group states the lesser of its
`transport/link/tx/batch_size` and 8,192, which is 8,192 at its defaults, and a zenoh-pico built
with its `make` states 8,192 too. To join one of those groups, a session states the same before
`z_open`, up to this build's value of `PICO_MULTICAST_BATCH_BYTES` in `build-statement.json`
(8,192):

```c
zp_config_insert(z_config_loan_mut(&config), ZEXT_CONFIG_LIMITS_KEY,
                 "PICO_MULTICAST_BATCH_BYTES=8192");
```

A session that states another batch than the group's members is not heard by them and does not
hear them.
