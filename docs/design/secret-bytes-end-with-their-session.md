# A secret ends with the last session that uses it

Status: design, 2026-12-23. The steps below are in the tree unless a row says otherwise.

A private key, a pre-shared key and a password reach a session as text of its config. Each used to
be freed as it was, and an identity or a pre-shared key was kept in a table of the process for the
program's life. The rule since: the bytes are overwritten where they lie before their block is given
back, a holder shares them instead of copying them, and none is held once the last session made of
it is gone.

## The types

- `wz_host_sync::wipe` and `wipe_room`: overwrite bytes (volatile stores). Text of a document is
  overwritten by the `zeroize` crate, through `wz_session_core::bounded::wipe_text`: that crate was
  already linked there, and builds with no host have no `wz-host-sync`.
- `wz_platform::secret_bytes::WipedBytes`: a buffer a secret is written in, wiped with its room.
- `wz_platform::secret_bytes::SecretBytes`: counted bytes. A clone is a count, not a copy.
- `wz_open_plan::secret_text::SecretText` and `EndpointTexts`: the same for text a document states.
  `SecretText::of` measures a text before it writes it, so nothing is left in a block it grew out of.
- `wz_capi_coop::tls`'s table of open material (`tls/shared.rs`): it holds `Weak` alone. An open finds
  a value and takes its count in one step under the table's lock, or makes one. A policy and each of
  its sessions hold a count, so a handshake or a teardown on another thread keeps the value past the
  close of its session, and whichever lets go last wipes it. Two sessions open at once with one
  material share it, as before; a session opened after the last close makes it again.

## Where a secret lies

| Place | Held as | Ends |
| --- | --- | --- |
| `wz-capi-pico` config values (`ConfigEntries`) | the config's own buffer | wiped on replace and drop; a copy moves live values only |
| `wz-capi-c` config leaves and `zext` members (`ConfigState`) | `Json5Value` | wiped on replace, removal and drop |
| the document a config is read by, and a config's file | `SecretText`, `WipedDocument` | once read |
| endpoint texts of a plan and of a zenoh host's links | `EndpointTexts` | with the plan or the session |
| a locator's inline PEM (`PemSource`) | text | on drop |
| a key file read by `wz_host_sync::file` | the reader's buffer | each block it grew out of, and the last with its holder |
| `CapiTlsConfig` keys, `TlsPsk.key` | `SecretBytes` | with the last holder |
| Mbed TLS identity and `Psk` on a host | counted by policy and session | with the last session; the C side wipes its own |
| rustls identity | `CertifiedKey`, counted by the config of each session | with the last session |
| the key as a PEM decodes, on its way to rustls | `KeyBytes` | once the provider has read it |
| the `dtls/` keys of a session (`HostDtls`) | `SecretBytes` | with the session |
| zenoh-c's signing identity (`wz-capi-c` `identity.rs`) | its buffers | wiped as they were |

## Which sessions hold the material when

The last close beside an open, and the last close beside a link in a handshake or a teardown, are
searched by the model checker (`tls/shared.rs`, module `searches`): in every schedule within its
bound a holder reads whole material until it lets go, the material is wiped once, and none is left
after the last holder. The counts themselves are `alloc::sync`'s, which the checker takes as one
step each.

## Limits

- A value moved by value leaves its bytes in the stack frames it passed through. No code of this
  tree can name those places, so they are not overwritten.
- The copies a TLS library makes are the library's. Mbed TLS wipes the PEM buffers, key slots and
  pre-shared keys it frees. rustls' PEM reader gives back the base64 it gathered as it is, and
  `ring` its key pairs.
- `std::fs::read` where a link reads its own file (`wz-tls-pem`) may grow; the block it ends in is
  the holder's to wipe.
- zenoh's own Rust `Config` states its secrets in upstream's types (`String`), and so does the
  `serde_json` value written of it. Only the text read back from it is wiped.
- A pico build with no TLS wipes no `usrpwd` password: such an image grows by nothing.
- A statement a config has no heap room for, or one below a `zext` value that is no object, is
  dropped as it was read.
- Memory swapped or dumped while a session is open holds its material.
- Roots and certificate chains are public. They stay made once for the program.
- An image with no heap keeps its identity in an `IdentitySlot`, for as long as it runs: it is the
  node's own identity, whose zid is the node's, and not a session's. A pre-shared key such an image
  states in a `static` lies in its flash, where nothing can be wiped.
