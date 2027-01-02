# stated-planes: a behaviour's bodies are reached through a table its door states

## 1. The form

A program links every body a shared path calls by name, whether or not it asks for the behaviour
the body serves. In this form each behaviour has one constant table of functions. Only the
behaviour's door names the table, and it writes the table's address into the session
(`engine/stated.rs`). A shared path calls the behaviour through the table; a session that finds no
table has none of that work to do. A program that never calls the door names nothing of the table,
so the linker leaves it and what it holds out. No second path by name stays beside the table.

A step is read by which bodies a program that does not call the door still links, and by the
image sizes the landing measures. Nothing is removed from a program that calls the door. A session
must not grow: the word a table takes is paid for by a field of the same behaviour that leaves the
session.

## 2. Steps

1. Periodic jobs. The door is a job's start. The table holds a job's run, its stop, and what a
   job's put owes a link that did not take it. The counter of the jobs' ids leaves the session for
   the jobs' table, which is what pays for the table's word.
2. What runs once an answer is over (`run_waiting` and the run of a link's node, about 8.6 KB of
   bodies by their names). Not built: its table takes a word of the session that no field of the
   behaviour was found to pay for. Read of the pico ABI's engine with `advanced` and
   `replay-cache`, one pointer more makes an x86-64 session 2416 -> 2424 B with threads and 1976 ->
   1984 B without; an i686 one stays 1728 and 1416 B. Narrowing `Answered::rooms` to 32 bits does
   not pay for it.

## 3. Reading behaviours: not built

Reading from several threads, a lease task beside a read, the tasks of a link path and the dispatch
task were estimated at about 93 KB of the library before any body was built. The form above does not
carry over to them as it is: a config asks for them and the open reads the config, so an open that
named their table would link it into every program. The config's door has to write the table's
address into the config, which is RAM a config holds, and the open copies it to the session.

The narrowest first step was the path tasks (`zext_config_set_path`, and the policy and document
doors that turn a lease task on). It would have left out the tasks' own loops alone, under about
10 KB by a reading of names, not measured; the table of tasks is still made at the open and a
sample is still handed to a dispatch lane from the read. It asks a word of the config that no field
was found to pay for. So it is not built.

Whether a later design can take the whole 93 KB is not established. It would have to put the read
bodies themselves behind doors, the making of the task table (`PathTaskTable::made`) and the hand to
a dispatch lane (`dispatch_sample`) among them. The bodies that estimate names (the owners', the
leader's, the path tasks', the dispatch lane's and what the thread body and the open hold of them) add
up to about 53 KB; what makes up the rest has not been traced to a body. Reading from several threads
is turned on by the policy setters alone, which name every policy, so a program that sets any policy
would link it; the owner thread's code is written out inside the host's thread body; and each table
needs its word of the session and of the config paid for.
