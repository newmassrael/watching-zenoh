# picolibc's malloc family, as zenoh-pico's allocator in the size ledger

Six files of picolibc's `libc/stdlib`, copied verbatim at their upstream paths from tag `1.8.12`
(commit `2ae376c6cdf4fef90ca2388ecf7a07457fa63cff`, https://github.com/picolibc/picolibc). Each
keeps its own license header (BSD-3-Clause, ARM Ltd); `mul_overflow.h` carries none upstream.

They are not part of any wz build. `scripts/lib/size_ledger_gate.py` compiles them with the flags of
the zenoh-pico reference and reads the allocator that reference's image links, so that the size
ledger's `heap` area compares allocator code with allocator code
(`docs/design/size-boundary-and-job-ratchets.md`). `deploy/size_ledger.json` (`allocator`) pins
each file by its sha256, and the gate refuses a file that differs: a change here is a new pin, taken
from upstream whole, never an edit.
