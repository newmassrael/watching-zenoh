# Running the zenoh conformance test suite from a test system

Status: reference, 2026-12-25.

How a test system outside this repository runs the test cases of `conformance/suite`: which
programs it starts, which calls it makes, and the form of what it gets back. The doc comments of
`crates/wz-conformance-run` are the definition of the calls; this page is the way through them.

## The parts

| part | what it is | who starts it |
|---|---|---|
| the executor | `crates/wz-conformance-run`, a Rust library: the lower tester, its links and the test cases | the test system links it and calls it |
| an upper tester | a program above one zenoh library, the implementation under test, driven over the test management protocol (`conformance/suite/tmp.toml`) | the test system, one process for each run |

No program of this repository runs a test case from a command line. A test system that is not
written in Rust links the executor through a program or a library of its own.
`crates/wz-integration-tests/tests/system/files/conformance_cases_netns.rs` is a whole test system
in one file and the example to copy.

## The upper testers

```text
cargo run --quiet -p wz-conformance-suite --example build_upper_testers
```

builds the program of every upper tester and prints a line for each, of three columns with a tab
between them: its id, the implementation it names, and the absolute path of the program, or
`not built: ` and why. It ends with 1 when one was not built. The columns are a contract: one is
added after the last, and none is changed.

Each program is started in one way:

```text
<program> <tmp-listen-address> <implementation> [<statement-digest>]
```

- `<tmp-listen-address>` is where it listens for the lower tester, as `127.0.0.1:7500`. With `-`
  its standard input is the listening socket (on Unix), so the test system binds the port and none
  is guessed.
- `<implementation>` is the second column of the line above; the program says it in its hello.
- `<statement-digest>` is the digest of the capability statement of the library it is above.

It serves one lower tester and ends with 0 once that one closes the channel, with 2 for arguments
it does not take and with another number when it failed. The library under test is in this process,
so a run begins with a new one.

`cargo run --quiet -p wz-conformance-suite --example upper_testers` prints which test case can run
above which library and what keeps the others out.

`cargo run --quiet -p wz-conformance-suite --example requirement_coverage` prints each sentence of the
requirements with the test cases that ask it, and why none does where none does: not written yet,
waiting for something, or shown by nothing a test case sees
(`conformance/suite/unasked/<requirement>.toml`). A purpose quotes the words of a requirement its test
case asks (`asks`), and a word that neither a purpose quotes nor a row has is refused.

A test case is files of its own and an entry in no list: the purpose
`conformance/suite/purposes/<part>/<id>.toml`, the documents `<id>*.scxml` under
`conformance/suite/ats` (`cases`, `components` and `configurations`), and what each library is expected to
answer, `ats/expected/<id>.toml`. The document of the whole suite is written from them when it is read;
`cargo run --quiet -p wz-conformance-suite --example suite_document` prints it.

## One run

1. **The answers of the implementation (PICS).** `wz_conformance_suite::upper::pics_of` has them for
   the upper testers of this repository. For another library the test system fills `Pics` itself, an
   answer for each item of `conformance/suite/pics.toml`.
2. **The list.** `cases(&pics)` gives every test case in the suite's order: its id (`TP-OPEN-1`), its
   configuration, its time limit, its links with the end the lower tester takes, the environment's
   items it reads (`needs`), what it asks of the lower tester's adapter beside carrying its messages
   (`asks_adapter`, by the messages of `conformance/suite/ac.toml`), whether the PICS selects it or which answers keep it out, and what a
   `fail` of it says (`fail_says`).
3. **The environment (PIXIT).** A map from an item of `conformance/suite/pixit.toml` to its answer as
   text. A test case reads the ones in its `needs`, and an item it does not read may be left out:
   - `X-LT-LOCATORS`: where the lower tester listens, for a case whose link has the end `Accepts`;
   - `X-IUT-LOCATORS`: where the implementation listens, for a case whose link has the end `Dials`.
     Both are `tcp/<ip>:<port>` with a numeric address and port, and the test case tells the upper
     tester to use them;
   - `X-GROUP-LOCATOR` and `X-LT-GROUP-INTERFACE`: the multicast group both join, for a case whose
     link has the end `Group`. The first is `udp/<group>:<port>` as the implementation takes it, its
     metadata and configuration included, and the test case tells the upper tester to open it; the
     second is the lower tester's own interface, by an address for an IPv4 group and by its index for
     an IPv6 one. Nobody else may be a member of the group during the run;
   - `X-IUT-BATCH-UNICAST`, `X-IUT-LEASE` and `X-IUT-KA-PER-LEASE`: what the implementation is
     configured with, where its PICS says a value is read from its configuration;
   - `X-TIMER-TOLERANCE-MS`: how far, in milliseconds, an instant the lower tester sees may be off
     the one it expects, for a case that judges when something comes (`TP-KA-1` and `TP-LEASE-1`
     to `TP-LEASE-6`). It
     holds the delays of the host the implementation runs on and of the test system's own, and is
     1000 at most. A host busier than that fails an implementation that did right. A test system
     that starts the implementation as a program of a Linux host avoids it by running itself on a
     clock of its own (`docs/deterministic-tests.md`, section 13), as this repository's tests do.
4. **The check.** `prepare(id, &pics, &pixit)` opens nothing. It gives a `Prepared`, or a `Refused`
   that names the item that is missing, not valid or not selected.
5. **The run.** `run(&prepared, over, clock, &mut log, &cancel)` holds the calling thread until the
   run ends. `over` is `Over::Live { upper, tap }`, the address the upper tester listens at and what
   is told of the octets of every link, or `Over::Recorded(&record)`, which starts nothing. `clock`
   is the test system's (`WallClock` is one), and `cancel` ends the run from another thread.
6. **The end.** The test system stops the upper tester.

`suite_revision()` names the suite the test cases are of: a digest of every file it is written in, as
`sha256:<64 hex digits>`. A test system that keeps verdicts keeps it beside them. The same value is the
same suite; another value says that a file changed, and not that a test case does something else. The
executor's own version is not in it: that is the revision of this repository it was built from.

## What a run ends with

| `Outcome` | what it says |
|---|---|
| `Judged { verdict, ended_at, error, record }` | the test case reached its verdict |
| `TestSystem { at, why, record }` | the test system failed, and nothing is said of the implementation: `at` is the upper tester, a link, the tap, the log, the suite or the record |
| `Cancelled { record }` | the test system cancelled the run |

| verdict (`Verdict::name`) | what it says |
|---|---|
| `pass` | the implementation did what the purpose's requirements say |
| `fail` | it did not, and the log's `verdict-set` record says why |
| `inconc` | the run did not get to what the purpose judges, as when a session was not opened |
| `none` | the test case ended without a verdict |
| `error` | `error` says why: a message a codec refused, the time limit, or a defect of the test case |

A `fail` breaks a requirement, or it does not follow a recommendation, which leaves the
implementation conforming. `CaseEntry::fail_says` tells the two apart before the run, by the strength
of what the purpose asks, and a report counts them apart: `RequirementBroken` or
`RecommendationNotFollowed`. No purpose asks a recommendation beside another procedure that binds, so
a `fail` is of one of them alone.

A test case the PICS does not select has no run and so no verdict: `cases` lists it as not selected.

## The log and the record

The **log** is handed to the caller's function as `LogRecord`s. `json` is one line of JSON. The first
line is the run's head, handed as the run begins:

```text
{"clock_at_us":"4116","schema":"sce-test-log.v1","suite":"zenoh_conformance","test_case":"tp_open_2","upper_tester":"127.0.0.1:44209"}
```

`clock_at_us` is what the caller's clock read at the run's instant 0, which is where the test case
starts: its links listen by then, and the upper tester was reached.

The others are handed as the run writes them, in their order. `at` is in microseconds of the run, and
every integer is written as text:

```text
{"at":"1024","component":"mtc","kind":"verdict-set","reason":"an OpenAck answered an OpenSyn of another cookie","verdict":"fail"}
{"at":"1128","kind":"test-case-ended","verdict":"fail"}
```

The kinds between them are `message-sent`, `message-detected` and `message-received` with the decoded
message, and those of the timers and the components. What the implementation sent that no codec reads
is in the last two as its octets, and the test case judges it. `octets` beside a line says which reads or writes
of the link held the message, as the tap counts them. No line says that the implementation ended a
link whose configuration has no adapter control port, nor how it did: the tap is told
(`crates/wz-conformance-lt/src/tap.rs` @ `fn ended(`).

The function is called on the thread that called `run`, which holds until the run has ended, and it
may cancel the run. The line of a message the test case sends is handed once the send has returned,
which is when its `octets` are known. The log of a run that is stopped, because it was cancelled or its test
system failed, ends there. What failed may be known only once the test case has ended, as of a record
that is not the run's, so a verdict in the log is the run's only where the outcome is `Judged`.

The lines of one run hold at most `MOST_LOG_OCTETS` together, the first aside. A run that was to
write more, as over an implementation that sends without end, is stopped there and ends with
`At::Log`. The bound is of what the run writes, so how fast the function takes its lines changes no
outcome. A run is handed as much of one link, each message counted with 128 octets beside its own.
What arrives past that is read and dropped, so the implementation never finds the link full. A run
that ended on what came before keeps its verdict, however fast the implementation sent the rest. A
run that went on past that place has none, and ends with `At::Link`, or with `At::UpperTester` where
it was the upper tester's channel.

The **record** is what crossed the lower tester's ports, one line of canonical JSON of the schema
`sce-test-trace.v1` (`Record::text`, `Record::parse`):

```text
{"inputs":[{"at":"255","octets":"A100...","port":"ut","type":"tmp_upper"}],"outputs":[{"at":"0","octets":"A100...","port":"ut","type":"tmp_lower"}],"schema":"sce-test-trace.v1","suite":"zenoh_conformance","test_case":"tp_open_2"}
```

Run again with `Over::Recorded`, and the PICS and PIXIT it was made with, it ends with the verdict it
ended with. A record that a changed test case no longer sends is refused with `At::Record`.
`conformance/suite/ats/records` holds one for a run of each test case, by the upper tester it was
above.

## The verdicts of the libraries here

`conformance/suite/ats/expected/<id>.toml` says of one test case which verdict each library of this
repository's upper testers has (`excluded` where its answers do not select the case, `error` where it
sends octets that are no message), and why with the sources that show it where a library does not
pass. The tests of the suite hold the libraries, the records and the executor to these files, so a
file that is wrong turns a test red (`crates/wz-conformance-suite/src/expected.rs` reads them).
