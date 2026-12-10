# A panic's report written as its parts, with no buffer

Status: withdrawn, 2026-12-10, step **drv-F2** of the register (`deploy/size_register.toml`):
built on `99a352ecbd` (`88dc9ba8d1`), measured larger in every case it names (section 6), and
taken out again. Driver area, family `platform` (`wz_cdylib_runtime`).

## 1. The contract

The panic path of a C library without `std` (`wz-cdylib-runtime`'s `panicked`) holds no
allocation and no formatting state: what panicked may be the heap itself, and a handler that
formats nothing links no formatting for any panic of the image. Its report is the place the panic
was raised (`panicked at FILE:LINE:COLUMN`, `std`'s first line) and nothing the handler builds
beyond the two numbers.

## 2. What the handler held

Before this step the report was assembled whole in a 512-byte buffer on the stack
(`PanicReport`): zeroed, each part copied in by an out-of-line writer (`text`, `number`,
`put`), a cut at the buffer's end found at a character's start and marked, then written to
standard error in one write. On a POSIX host the buffer is state the report does not need: the
file name already lies in the binary, the separators are constants, and only the two numbers are
made. The client read `reported_at` 370 B with its writers `number` 187 and `text` 129 at
`ff844ae29d` (explain of `pico-client-coop-nostd`).

## 3. The structure

- On a POSIX host, without `panic-report-formatted`: the report is seven parts
  (`report_parts`): the constant head, the place's file as it lies, the line and the column in
  decimal (`decimal`, ten bytes of the frame each), the separators and the line's end. They are
  written in one gathered write (`writev`), so another thread's write does not land inside the
  line, as the one write of the buffer did not. A write cut short (a signal, a pipe with no room)
  is finished part by part from the byte it stopped at (`each_unwritten`). No buffer, no cut: a
  file name longer than the buffer was cut before, and is written whole now.
- On Windows the debugger is handed the report as one C string (`OutputDebugStringA`), so the
  buffer stays there; the formatted build (`panic-report-formatted`, a debug build's) formats the
  message into the same buffer. `PanicReport` is compiled only for those two and the tests.
- The digit writer is one body (`decimal`) for both forms.

## 4. Tests

- `a_reports_parts_joined_are_its_line`: the parts of a place, joined, are the buffer's line of
  the same place; a report of no place is its one part. Red if a part is dropped, reordered or a
  number is written short.
- `a_write_cut_short_is_finished_from_where_it_stopped`: for every byte a write could stop at,
  what is written after it is the report past that byte. Red if a cut part is written again from
  its start, a part is passed over, or a part past the cut is cut too.
- The buffer's tests stay for the forms that keep it.

## 5. Expected

Read on the client after the build; the bytes are the buffer's zeroing and copy and the cut's
character search, against two calls of `decimal` and the gathered write. Estimate -250 to -500 B
in the driver area of every POSIX host case.

## 6. Measured, and withdrawn

`size_ledger_gate.py --explain` at `045f1222ae` against `ff844ae29d`: `wz_cdylib_runtime`
+184 B in pico-client-coop-nostd, its on-use form and pico-peer-coop alike. `reported_at` is
849 B where it and its writers were 686 (370, `number` 187, `text` 129): the seven parts are
two arrays of the frame (the slices, then the gathered write's entries made of them), and the
finish of a write cut short is a loop over them with the plain write inlined, more than the
buffer's copies and its cut. Parts written one write each would be smaller, but another thread's
write could then land inside the line, which the one write of the buffer never lets.

The buffer form stays. It holds the contract of section 1 already: it allocates nothing, links
no formatting, and its state is a frame of the handler's own. The step moved no byte its way.
