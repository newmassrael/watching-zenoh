# Configuration

A session is configured as zenoh-pico configures it, and the library's own files describe what it
adds.

## zenoh-pico's keys

A session is configured as zenoh-pico configures it: `z_config_default`, then `zp_config_insert`
with zenoh-pico's keys (`Z_CONFIG_MODE_KEY`, `Z_CONFIG_CONNECT_KEY`, `Z_CONFIG_LISTEN_KEY`, ...).

## The files in config

The library's own files are in `config\`:

- `message-catalog.sample.json5`: a message catalog of two nodes, a protected and supervised
  periodic message and an event message with a replay depth and a segment profile. Every name and
  value in it is made up. It is the catalog the library's own tests read, and the package's test
  reads it through `zext_message_catalog_new` of the library it ships with. A program passes the
  text of its own catalog to that door.
- `message-catalog.schema.json`: the shape of a catalog, with the words of each refusal.
- `config.schema.json`: the policies and limits a stage after the build may decide, the shape
  of the `zext` member of a configuration document ([Choosing policies and limits at run time](runtime-config.md)). Their values in this build are
  in `build-statement.json`.
