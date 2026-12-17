# The heap cell under a per-session bound: one allocation body against the three stores

The question, as ruled on 2026-12-17: a session keeps a bound on its own memory, so that no
session can take what another needs. Can the three stores the sessions keep their places in
(`wz_session_core::chunks`, `wz_session_core::byte_cells`, `wz_runtime_coop::link_cells`) become one
allocation body, with a limit of one word for each session, and keep that bound? Below are the
bodies the images link and what each structure holds in RAM, case by case. The cell loses, and it
is accepted under the name **per-session memory bound** (`deploy/size_register.toml`, `[[accept]]`).

## 1. What the three stores link

Read on 2026-12-17 from the ledger's explain reports (zenoh-pico pin `6a881c21dad1`), heap area,
every body the report names for the three owners and their sub-owners. A body inlined at a caller
is counted at that caller.

| part | api-coop-nostd | client-coop-nostd | peer-coop |
|---|---:|---:|---:|
| allocation bodies: the free lists' take, give and walk (`give_place`, `take_chain`, `give_at`, `give_chain`, `take_at`, `step_along`, `ChunkSpan`, `take`), the cells' claim and count (`LentByteCells::claim`, `CountedByteCells::claim`, `in_use`), the link cells' heads (`lent_head`, `heap_head`, `give_back`) | 1,318 | 859 | 888 |
| a link's count of its holders (`link_cells::hold`, `let_go`, `release`) | 150 | 136 | 136 |
| uses at callers: the advanced cache's chain walks, the places written as a session is assembled, the pools' region, transport rows | 1,729 | 584 | 631 |
| bodies under the report's list | 159 | 0 | 20 |
| the three owners | 3,356 | 1,579 | 1,675 |

Only the first row is what an allocator replaces. A link's count stays, as any shared link is
counted. The uses at callers stay as well: under an allocator they become its calls and their
callers' work.

## 2. The one allocation body

No wz body is a general allocator in these images. The one these cases link is zenoh-pico's, in
its heap area: `malloc` 371, `__malloc_grow_chunk` 283, `cfree` 235, and the lines of
`local-malloc.h` inlined into those three 167. That is 1,056 bytes; `realloc` is left out, as no
store resizes a place. The session's word costs a compare and an add at each take and a subtract
at each give, and a block has to name its session for its give to find the word. No measured body
carries that, so it is counted here as 0, which favours the allocator.

## 3. Bytes

| case | the stores' allocation bodies | one allocation body | difference |
|---|---:|---:|---:|
| api-coop-nostd | 1,318 | at least 1,056 | at most -262 |
| client-coop-nostd | 859 | at least 1,056 | at least +197 |
| peer-coop | 888 | at least 1,056 | at least +168 |

## 4. RAM

Today every place is a row of the session's arena, laid when the session opens:
- no header on a place, and no free list to search;
- every count the config states is admitted, exactly, whatever the session's order of takes and
  gives, as each class holds its own rows;
- the bound is the arena's size, and it holds by construction.

An allocator keeps the bound only with more RAM:

- **One shared heap, one word for each session.** A session under its word can still be refused
  once another session has fragmented the shared heap. The guarantee then holds only on a heap of
  about M(1 + ½ log2 n) bytes for sessions whose bounds sum to M (Robson, "Bounds for some
  functions concerning dynamic storage allocation", JACM 21(3), 1974), where n is the ratio of the
  largest block to the smallest. The largest block a session holds is 4,096 bytes (the rejoin
  staging, `MemberRejoin<2, 4096>`, in the linked bodies). Over 16-byte blocks that is n = 256 and
  five times the RAM of the bounds. Every block also carries a header word.
- **One heap for each session.** Each session's region is then its bound, as today. But to admit
  the counts its config states, the region needs the same factor over its own sum, or the session
  is refused before it reaches them.
- **One word for each class of each session.** This keeps today's RAM, and it is today's
  structure: a count for each class over rows of each class. Nothing is replaced.

## 5. Verdict

The allocator saves at most 262 bytes in api-coop-nostd and costs at least 197 in
client-coop-nostd and 168 in peer-coop. Keeping the per-session bound under it costs a header word
for each block plus the fragmentation headroom of section 4, or else the guarantee is lost. It
loses in every case.

The heap cell is accepted in the three cases, against zenoh-pico's 1,521. zenoh-pico has no bound
on a session's memory: its sessions take every place from the process's one allocator.
