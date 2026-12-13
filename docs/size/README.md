# Size work: the register's view

Written from `deploy/size_register.toml` on every landing by the landing's derive
(`size_register_gate.py --write-view`, the action `size-view` of bx.toml): edit the register,
never this file, and do not commit it. The rows are the explain reports' bytes of each family of
work in each area of
each case (wz against zenoh-pico); the steps are the ones their designs state.

## pico-api-coop-nostd

Read at `f4a5cf0e13` on 2026-12-10, zenoh-pico `6a881c21dad1`.

The image: wz 579,008 B against zenoh-pico 302,040 B (1.92); at 1.0 wz is 302,040 B, 276,968 B less.

Over zenoh-pico in its losing cells: 335,743 B. The steps still to land that name this case estimate 11,236 to 29,608 B.

| area | family | kind | wz | pico | ratio | over | steps |
|---|---|---|---:|---:|---:|---:|---|
| doors | doors | PM | 120,028 | 74,440 | 1.61 | 45,588 | edge-DR1 (landed), edge-DR2 (landed), edge-DR3 (landed), edge-DR3b (not-started), edge-DR4 (landed), edge-DK1 (withdrawn), edge-AV2 (landed), edge-AV3 (landed), D3-left (folded), img-S3 (folded), left-doors (not-started) |
| sessions | declare | PM | 40,196 | 5,544 | 7.25 | 34,652 | rem-P1 (landed), rem-P4 (withdrawn), rem-P1r (landed), rem-fold (landed), abi-6a-1 (landed), rem-U1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started), LR-1 (landed), LR-6 (not-started) |
| sessions | multicast | W | 30,273 | 83 | 364.73 | 30,190 | D2-left (landed), GK4 (landed), GK2 (landed), GK3 (landed), GK2c (landed), GK3c (landed), GK5a (landed), GK5b (landed), GK5c (landed), group-turn (not-started), GKN-1 (landed), GKN-2 (landed), GKN-3 (landed), GKN-4 (not-started), GKN-5 (not-started), img-S2 (folded), group-final-drop (withdrawn), AX-3 (folded), left-reread (not-started) |
| sessions | publish-tx | P | 29,307 | 534 | 54.88 | 28,773 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), S3-1d (folded), S3-1e (landed), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), AX-4 (folded), cap-A (landed), cap-B (landed), cap-E (not-started) |
| codec | codec | P | 58,762 | 36,707 | 1.60 | 22,055 | D7-G1a (landed), D7-G1c (landed), D7-G1b (landed), D7-R1 (landed), codec-C5 (folded), codec-C6 (branch), codec-C8 (not-started), codec-C9 (branch), codec-C10 (landed), codec-C11 (landed), codec-C12 (not-started), D7-G2 (withdrawn), D7-G3 (landed), D7-R2 (folded), img-S8 (folded), AX-2b (not-started) |
| sessions | read-turn | P | 21,038 | 3 | 7012.67 | 21,035 | D1.5c (landed), rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), AX-1 (folded), left-read (not-started), LR-1 (landed), LR-2 (folded), LR-3 (folded), LR-4 (folded), LR-5 (folded), LR-6 (not-started), site-R1 (landed) |
| sessions | open-close | PM | 21,312 | 3,266 | 6.53 | 18,046 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded), LR-1 (landed), LR-6 (not-started) |
| sessions | query | P | 30,933 | 15,871 | 1.95 | 15,062 | get-G1 (landed), get-G1b (withdrawn), get-G2 (landed), get-G3 (landed), irb-R1 (landed), D3-left (folded), D9-left (withdrawn), AX-2a (landed), group-final-drop (withdrawn), AX-2b (not-started), AX-4g (landed), LR-1 (landed), LR-6 (not-started), site-R1 (landed) |
| sessions | inbound | P | 15,739 | 3,143 | 5.01 | 12,596 | D1.5c (landed), rem-U2 (landed), codec-C6 (branch), D1-left (landed), D7-R2 (folded), img-S1 (folded), AX-2a (landed), rx-route (withdrawn), left-read (not-started), LR-1 (landed), LR-6 (not-started), site-R1 (landed) |
| driver | read-turn | P | 11,794 | 953 | 12.38 | 10,841 | D1.5c (landed), rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), AX-1 (folded), left-read (not-started), LR-1 (landed), LR-2 (folded), LR-3 (folded), LR-4 (folded), LR-5 (folded), LR-6 (not-started), site-R1 (landed) |
| sessions | peers | P | 13,034 | 2,924 | 4.46 | 10,110 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), census-A1p (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| driver | multicast | W | 13,219 | 4,159 | 3.18 | 9,060 | D2-left (landed), GK4 (landed), GK2 (landed), GK3 (landed), GK2c (landed), GK3c (landed), GK5a (landed), GK5b (landed), GK5c (landed), group-turn (not-started), GKN-1 (landed), GKN-2 (landed), GKN-3 (landed), GKN-4 (not-started), GKN-5 (not-started), img-S2 (folded), group-final-drop (withdrawn), AX-3 (folded), left-reread (not-started) |
| driver | peers | P | 9,325 | 605 | 15.41 | 8,720 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), census-A1p (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| sessions | advanced | W | 7,417 | 942 | 7.87 | 6,475 | abi-6a-1d (landed), edge-AV2 (landed), edge-AV3 (landed), img-S9 (folded), cap-D (landed), cap-C (not-started), left-advanced (not-started) |
| sessions | text | P | 6,317 | 0 | - | 6,317 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), text-1 (landed), left-text (not-started) |
| driver | links | PM | 10,311 | 6,409 | 1.61 | 3,902 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), img-S10 (folded), LR-5 (folded) |
| transport | inbound | P | 3,720 | 0 | - | 3,720 | D1.5c (landed), rem-U2 (landed), codec-C6 (branch), D1-left (landed), D7-R2 (folded), img-S1 (folded), AX-2a (landed), rx-route (withdrawn), left-read (not-started), LR-1 (landed), LR-6 (not-started), site-R1 (landed) |
| driver | publish-tx | P | 3,583 | 254 | 14.11 | 3,329 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), S3-1d (folded), S3-1e (landed), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), AX-4 (folded), cap-A (landed), cap-B (landed), cap-E (not-started) |
| sessions | interest-replay | P | 11,319 | 8,092 | 1.40 | 3,227 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| heap | heap | M | 4,590 | 1,521 | 3.02 | 3,069 | D5-left (landed), img-S5 (folded), left-heap (not-started) |
| transport | publish-tx | P | 6,650 | 3,807 | 1.75 | 2,843 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), S3-1d (folded), S3-1e (landed), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), AX-4 (folded), cap-A (landed), cap-B (landed), cap-E (not-started) |
| sessions | rest | unread | 3,612 | 1,080 | 3.34 | 2,532 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| driver | scouting | P | 2,393 | 4 | 598.25 | 2,389 | B1b (withdrawn), scout-R1 (landed), B1b2 (landed), edge-SW1 (landed), edge-SW2 (landed), img-S10 (folded), text-1 (landed), left-scouting (not-started) |
| sessions | lease | P | 2,338 | 79 | 29.59 | 2,259 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| sessions | matching | P | 5,366 | 3,227 | 1.66 | 2,139 | D4-left (withdrawn), D9-left (withdrawn), left-matching (not-started) |
| driver | open-close | PM | 2,304 | 233 | 9.89 | 2,071 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded), LR-1 (landed), LR-6 (not-started) |
| sessions | scouting | P | 4,607 | 2,597 | 1.77 | 2,010 | B1b (withdrawn), scout-R1 (landed), B1b2 (landed), edge-SW1 (landed), edge-SW2 (landed), img-S10 (folded), text-1 (landed), left-scouting (not-started) |
| sessions | transport | P | 2,106 | 157 | 13.41 | 1,949 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started), LR-1 (landed), LR-4 (folded), LR-6 (not-started) |
| sessions | residue | P | 1,807 | 0 | - | 1,807 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| transport | interest-replay | P | 1,741 | 0 | - | 1,741 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| transport | transport | P | 8,808 | 7,075 | 1.24 | 1,733 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started), LR-1 (landed), LR-4 (folded), LR-6 (not-started) |
| driver | interfaces | P | 2,084 | 388 | 5.37 | 1,696 | B1b2 (landed), edge-SW2 (landed), text-1 (landed), left-scouting (not-started) |
| driver | residue | P | 1,396 | 0 | - | 1,396 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| driver | inbound | P | 1,236 | 0 | - | 1,236 | D1.5c (landed), rem-U2 (landed), codec-C6 (branch), D1-left (landed), D7-R2 (folded), img-S1 (folded), AX-2a (landed), rx-route (withdrawn), left-read (not-started), LR-1 (landed), LR-6 (not-started), site-R1 (landed) |
| sessions | links | PM | 1,352 | 129 | 10.48 | 1,223 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), img-S10 (folded), LR-5 (folded) |
| sessions | sieve | W | 1,127 | 0 | - | 1,127 | sieve-W (landed), left-reread (not-started) |
| driver | transport | P | 1,121 | 27 | 41.52 | 1,094 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started), LR-1 (landed), LR-4 (folded), LR-6 (not-started) |
| driver | tasks | P | 1,058 | 5 | 211.60 | 1,053 | rem-P7 (folded), irb-R1 (landed), D6-left (withdrawn), left-platform (not-started) |
| driver | query | P | 1,482 | 457 | 3.24 | 1,025 | get-G1 (landed), get-G1b (withdrawn), get-G2 (landed), get-G3 (landed), irb-R1 (landed), D3-left (folded), D9-left (withdrawn), AX-2a (landed), group-final-drop (withdrawn), AX-2b (not-started), AX-4g (landed), LR-1 (landed), LR-6 (not-started), site-R1 (landed) |
| sessions | platform | P | 1,054 | 158 | 6.67 | 896 | irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| driver | advanced | W | 902 | 124 | 7.27 | 778 | abi-6a-1d (landed), edge-AV2 (landed), edge-AV3 (landed), img-S9 (folded), cap-D (landed), cap-C (not-started), left-advanced (not-started) |
| transport | platform | P | 699 | 0 | - | 699 | irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| driver | interest-replay | P | 623 | 0 | - | 623 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| driver | declare | PM | 508 | 0 | - | 508 | rem-P1 (landed), rem-P4 (withdrawn), rem-P1r (landed), rem-fold (landed), abi-6a-1 (landed), rem-U1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started), LR-1 (landed), LR-6 (not-started) |
| transport | advanced | W | 373 | 0 | - | 373 | abi-6a-1d (landed), edge-AV2 (landed), edge-AV3 (landed), img-S9 (folded), cap-D (landed), cap-C (not-started), left-advanced (not-started) |
| transport | query | P | 487 | 124 | 3.93 | 363 | get-G1 (landed), get-G1b (withdrawn), get-G2 (landed), get-G3 (landed), irb-R1 (landed), D3-left (folded), D9-left (withdrawn), AX-2a (landed), group-final-drop (withdrawn), AX-2b (not-started), AX-4g (landed), LR-1 (landed), LR-6 (not-started), site-R1 (landed) |
| transport | rest | unread | 755 | 400 | 1.89 | 355 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| transport | links | PM | 323 | 10 | 32.30 | 313 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), img-S10 (folded), LR-5 (folded) |
| driver | lease | P | 556 | 358 | 1.55 | 198 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| transport | scouting | P | 147 | 0 | - | 147 | B1b (withdrawn), scout-R1 (landed), B1b2 (landed), edge-SW1 (landed), edge-SW2 (landed), img-S10 (folded), text-1 (landed), left-scouting (not-started) |
| driver | admin | W | 134 | 0 | - | 134 | irb-R2 (not-started), D3-left (folded), D6-left (withdrawn), left-platform (not-started) |
| driver | liveliness | P | 114 | 0 | - | 114 | S4-liveliness (not-started), irb-R1 (landed), D3-left (folded) |
| driver | matching | P | 113 | 0 | - | 113 | D4-left (withdrawn), D9-left (withdrawn), left-matching (not-started) |
| driver | payload | P | 21 | 0 | - | 21 | irb-R2 (not-started), D3-left (folded) |
| transport | residue | P | 18 | 0 | - | 18 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| transport | text | P | 18 | 37 | 0.49 | -19 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), text-1 (landed), left-text (not-started) |
| transport | open-close | PM | 246 | 274 | 0.90 | -28 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded), LR-1 (landed), LR-6 (not-started) |
| sessions | tasks | P | 1,288 | 1,327 | 0.97 | -39 | rem-P7 (folded), irb-R1 (landed), D6-left (withdrawn), left-platform (not-started) |
| sessions | admin | W | 850 | 988 | 0.86 | -138 | irb-R2 (not-started), D3-left (folded), D6-left (withdrawn), left-platform (not-started) |
| transport | admin | W | 0 | 162 | 0.00 | -162 | irb-R2 (not-started), D3-left (folded), D6-left (withdrawn), left-platform (not-started) |
| transport | declare | PM | 14 | 233 | 0.06 | -219 | rem-P1 (landed), rem-P4 (withdrawn), rem-P1r (landed), rem-fold (landed), abi-6a-1 (landed), rem-U1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started), LR-1 (landed), LR-6 (not-started) |
| transport | lease | P | 852 | 1,397 | 0.61 | -545 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| transport | read-turn | P | 2,056 | 2,620 | 0.78 | -564 | D1.5c (landed), rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), AX-1 (folded), left-read (not-started), LR-1 (landed), LR-2 (folded), LR-3 (folded), LR-4 (folded), LR-5 (folded), LR-6 (not-started), site-R1 (landed) |
| sessions | payload | P | 961 | 1,873 | 0.51 | -912 | irb-R2 (not-started), D3-left (folded) |
| transport | peers | P | 3,097 | 4,145 | 0.75 | -1,048 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), census-A1p (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| driver | rest | unread | 2,462 | 4,048 | 0.61 | -1,586 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| driver | platform | P | 2,692 | 4,309 | 0.62 | -1,617 | irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| transport | multicast | W | 5,580 | 7,378 | 0.76 | -1,798 | D2-left (landed), GK4 (landed), GK2 (landed), GK3 (landed), GK2c (landed), GK3c (landed), GK5a (landed), GK5b (landed), GK5c (landed), group-turn (not-started), GKN-1 (landed), GKN-2 (landed), GKN-3 (landed), GKN-4 (not-started), GKN-5 (not-started), img-S2 (folded), group-final-drop (withdrawn), AX-3 (folded), left-reread (not-started) |
| driver | text | P | 1,555 | 3,751 | 0.41 | -2,196 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), text-1 (landed), left-text (not-started) |
| sessions | liveliness | P | 2,142 | 4,400 | 0.49 | -2,258 | S4-liveliness (not-started), irb-R1 (landed), D3-left (folded) |
| keyexpr | keyexpr | P | 9,722 | 14,439 | 0.67 | -4,717 | kx-C1 (landed), kx-M1 (landed), kx-M2 (not-started) |
| language | language | P | 23,841 | 64,770 | 0.37 | -40,929 | - |

## pico-client-coop-nostd

Read at `f4a5cf0e13` on 2026-12-10, zenoh-pico `6a881c21dad1`.

The image: wz 206,611 B against zenoh-pico 172,021 B (1.20); at 1.0 wz is 172,021 B, 34,590 B less.

Over zenoh-pico in its losing cells: 91,698 B. The steps still to land that name this case estimate 3,286 to 10,019 B.

| area | family | kind | wz | pico | ratio | over | steps |
|---|---|---|---:|---:|---:|---:|---|
| sessions | declare | PM | 22,166 | 4,763 | 4.65 | 17,403 | rem-P1 (landed), rem-P4 (withdrawn), rem-P1b (withdrawn), rem-P1r (landed), rem-fold (landed), abi-6a-1 (landed), rem-U1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| sessions | publish-tx | P | 16,331 | 518 | 31.53 | 15,813 | rem-P2 (landed), rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-4 (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), S3-1e (landed), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| doors | doors | PM | 32,831 | 19,034 | 1.72 | 13,797 | edge-DR3 (landed), edge-DR3b (not-started), edge-DR4 (landed), edge-DK1 (withdrawn), edge-DS1 (landed), D3-left (folded), img-S3 (folded), left-doors (not-started) |
| sessions | open-close | PM | 8,704 | 2,374 | 3.67 | 6,330 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), close-D1 (landed), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| driver | peers | P | 4,605 | 257 | 17.92 | 4,348 | cfg-L1 (not-started), close-D1 (landed), rem-P8 (withdrawn), B1a (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| driver | read-turn | P | 5,214 | 887 | 5.88 | 4,327 | D1.5c (landed), rem-E3 (landed), rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started), LR-2 (folded), LR-4 (folded), site-R1 (landed) |
| sessions | read-turn | P | 3,551 | 0 | - | 3,551 | D1.5c (landed), rem-E3 (landed), rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started), LR-2 (folded), LR-4 (folded), site-R1 (landed) |
| transport | inbound | P | 3,220 | 0 | - | 3,220 | D1.5c (landed), rem-U2 (landed), codec-C6 (branch), D1-left (landed), D7-R2 (folded), img-S1 (folded), rx-route (withdrawn), left-read (not-started), site-R1 (landed) |
| driver | links | PM | 8,980 | 6,263 | 1.43 | 2,717 | rem-P3 (folded), abi-6a-2 (landed), rem-E3 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| sessions | text | P | 2,628 | 0 | - | 2,628 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), text-1 (landed), left-text (not-started) |
| driver | publish-tx | P | 1,901 | 254 | 7.48 | 1,647 | rem-P2 (landed), rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-4 (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), S3-1e (landed), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| driver | rest | unread | 1,627 | 48 | 33.90 | 1,579 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| sessions | matching | P | 4,042 | 2,848 | 1.42 | 1,194 | D4-left (withdrawn), D9-left (withdrawn), left-matching (not-started) |
| heap | heap | M | 2,655 | 1,521 | 1.75 | 1,134 | D5-left (landed), img-S5 (folded), left-heap (not-started) |
| sessions | sieve | W | 1,127 | 0 | - | 1,127 | sieve-W (landed), left-reread (not-started) |
| sessions | transport | P | 1,152 | 28 | 41.14 | 1,124 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started), LR-4 (folded) |
| transport | publish-tx | P | 4,410 | 3,524 | 1.25 | 886 | rem-P2 (landed), rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-4 (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), S3-1e (landed), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| sessions | inbound | P | 3,670 | 2,903 | 1.26 | 767 | D1.5c (landed), rem-U2 (landed), codec-C6 (branch), D1-left (landed), D7-R2 (folded), img-S1 (folded), rx-route (withdrawn), left-read (not-started), site-R1 (landed) |
| sessions | rest | unread | 1,464 | 716 | 2.04 | 748 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| transport | platform | P | 641 | 0 | - | 641 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| driver | open-close | PM | 940 | 312 | 3.01 | 628 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), close-D1 (landed), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| transport | transport | P | 6,753 | 6,176 | 1.09 | 577 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started), LR-4 (folded) |
| transport | peers | P | 2,258 | 1,708 | 1.32 | 550 | cfg-L1 (not-started), close-D1 (landed), rem-P8 (withdrawn), B1a (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| transport | rest | unread | 542 | 8 | 67.75 | 534 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| sessions | residue | P | 532 | 0 | - | 532 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| transport | interest-replay | P | 528 | 0 | - | 528 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| driver | inbound | P | 479 | 0 | - | 479 | D1.5c (landed), rem-U2 (landed), codec-C6 (branch), D1-left (landed), D7-R2 (folded), img-S1 (folded), rx-route (withdrawn), left-read (not-started), site-R1 (landed) |
| sessions | links | PM | 461 | 0 | - | 461 | rem-P3 (folded), abi-6a-2 (landed), rem-E3 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| driver | residue | P | 423 | 0 | - | 423 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| sessions | lease | P | 452 | 47 | 9.62 | 405 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| transport | links | PM | 313 | 10 | 31.30 | 303 | rem-P3 (folded), abi-6a-2 (landed), rem-E3 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| sessions | peers | P | 2,910 | 2,633 | 1.11 | 277 | cfg-L1 (not-started), close-D1 (landed), rem-P8 (withdrawn), B1a (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| transport | lease | P | 916 | 647 | 1.42 | 269 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| driver | transport | P | 256 | 0 | - | 256 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started), LR-4 (folded) |
| sessions | multicast | W | 164 | 0 | - | 164 | D2-left (landed), img-S2 (folded), left-reread (not-started) |
| driver | query | P | 212 | 112 | 1.89 | 100 | S4-query (not-started), irb-R1 (landed), D3-left (folded), D9-left (withdrawn), site-R1 (landed) |
| driver | interest-replay | P | 91 | 0 | - | 91 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| driver | declare | PM | 81 | 0 | - | 81 | rem-P1 (landed), rem-P4 (withdrawn), rem-P1b (withdrawn), rem-P1r (landed), rem-fold (landed), abi-6a-1 (landed), rem-U1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| driver | payload | P | 21 | 0 | - | 21 | irb-R2 (not-started), D3-left (folded) |
| transport | residue | P | 21 | 0 | - | 21 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| driver | matching | P | 8 | 0 | - | 8 | D4-left (withdrawn), D9-left (withdrawn), left-matching (not-started) |
| transport | declare | PM | 7 | 0 | - | 7 | rem-P1 (landed), rem-P4 (withdrawn), rem-P1b (withdrawn), rem-P1r (landed), rem-fold (landed), abi-6a-1 (landed), rem-U1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| driver | lease | P | 234 | 232 | 1.01 | 2 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| driver | tasks | P | 0 | 15 | 0.00 | -15 | rem-P7 (folded), irb-R1 (landed), D6-left (withdrawn), left-platform (not-started) |
| sessions | platform | P | 74 | 92 | 0.80 | -18 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| transport | text | P | 0 | 37 | 0.00 | -37 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), text-1 (landed), left-text (not-started) |
| sessions | scouting | P | 0 | 104 | 0.00 | -104 | scout-R1 (landed), B1b2 (landed), img-S10 (folded), text-1 (landed), left-scouting (not-started) |
| transport | multicast | W | 0 | 220 | 0.00 | -220 | D2-left (landed), img-S2 (folded), left-reread (not-started) |
| sessions | advanced | W | 0 | 224 | 0.00 | -224 | abi-6a-1d (landed), img-S9 (folded), cap-D (landed), cap-C (not-started), left-advanced (not-started) |
| transport | open-close | PM | 12 | 274 | 0.04 | -262 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), close-D1 (landed), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| sessions | liveliness | P | 0 | 382 | 0.00 | -382 | irb-R1 (landed), D3-left (folded) |
| driver | interfaces | P | 0 | 388 | 0.00 | -388 | B1b2 (landed), text-1 (landed), left-scouting (not-started) |
| transport | read-turn | P | 859 | 1,347 | 0.64 | -488 | D1.5c (landed), rem-E3 (landed), rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started), LR-2 (folded), LR-4 (folded), site-R1 (landed) |
| sessions | query | P | 334 | 1,174 | 0.28 | -840 | S4-query (not-started), irb-R1 (landed), D3-left (folded), D9-left (withdrawn), site-R1 (landed) |
| sessions | tasks | P | 0 | 1,038 | 0.00 | -1,038 | rem-P7 (folded), irb-R1 (landed), D6-left (withdrawn), left-platform (not-started) |
| sessions | payload | P | 592 | 1,840 | 0.32 | -1,248 | irb-R2 (not-started), D3-left (folded) |
| driver | platform | P | 2,048 | 3,530 | 0.58 | -1,482 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| driver | text | P | 1,230 | 3,751 | 0.33 | -2,521 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), text-1 (landed), left-text (not-started) |
| sessions | interest-replay | P | 2,860 | 5,824 | 0.49 | -2,964 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| keyexpr | keyexpr | P | 9,149 | 13,490 | 0.68 | -4,341 | kx-C1 (landed), kx-M1 (landed), kx-M2 (not-started) |
| codec | codec | P | 31,029 | 35,440 | 0.88 | -4,411 | D7-G1a (landed), D7-G1c (landed), D7-G1b (landed), D7-R1 (landed), codec-C6 (branch), D7-G2 (withdrawn), D7-G3 (landed), D7-R2 (folded), img-S8 (folded) |
| language | language | P | 8,903 | 45,028 | 0.20 | -36,125 | - |

## pico-client-coop-nostd-on-use

Read at `f4a5cf0e13` on 2026-12-10, zenoh-pico `6a881c21dad1`.

The image: wz 211,323 B against zenoh-pico 172,021 B (1.23); at 1.0 wz is 172,021 B, 39,302 B less.

Over zenoh-pico in its losing cells: 98,226 B. The steps still to land that name this case estimate 2,286 to 7,519 B.

| area | family | kind | wz | pico | ratio | over | steps |
|---|---|---|---:|---:|---:|---:|---|
| sessions | declare | PM | 23,068 | 4,763 | 4.84 | 18,305 | rem-P4 (withdrawn), abi-6a-1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| sessions | publish-tx | P | 15,839 | 518 | 30.58 | 15,321 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| doors | doors | PM | 32,857 | 19,034 | 1.73 | 13,823 | edge-DR3 (landed), edge-DR3b (not-started), edge-DR4 (landed), edge-DK1 (withdrawn), edge-DS1 (landed), D3-left (folded), img-S3 (folded), left-doors (not-started) |
| sessions | open-close | PM | 8,800 | 2,374 | 3.71 | 6,426 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| driver | read-turn | P | 5,302 | 887 | 5.98 | 4,415 | rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| driver | peers | P | 4,587 | 257 | 17.85 | 4,330 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), cap-B (landed), cap-C (not-started) |
| sessions | read-turn | P | 3,576 | 0 | - | 3,576 | rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| transport | inbound | P | 3,154 | 0 | - | 3,154 | rem-U2 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| sessions | rest | unread | 3,566 | 716 | 4.98 | 2,850 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| sessions | text | P | 2,761 | 0 | - | 2,761 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), left-text (not-started) |
| driver | links | PM | 8,945 | 6,263 | 1.43 | 2,682 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| sessions | inbound | P | 5,296 | 2,903 | 1.82 | 2,393 | rem-U2 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| heap | heap | M | 3,635 | 1,521 | 2.39 | 2,114 | D5-left (landed), img-S5 (folded), left-heap (not-started) |
| sessions | peers | P | 4,463 | 2,633 | 1.70 | 1,830 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), cap-B (landed), cap-C (not-started) |
| driver | publish-tx | P | 1,901 | 254 | 7.48 | 1,647 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| driver | rest | unread | 1,663 | 48 | 34.65 | 1,615 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| sessions | matching | P | 4,163 | 2,848 | 1.46 | 1,315 | D4-left (withdrawn), D9-left (withdrawn), left-matching (not-started) |
| sessions | sieve | W | 1,127 | 0 | - | 1,127 | sieve-W (landed), left-reread (not-started) |
| sessions | transport | P | 1,152 | 28 | 41.14 | 1,124 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started) |
| transport | publish-tx | P | 4,410 | 3,524 | 1.25 | 886 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| transport | platform | P | 641 | 0 | - | 641 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| driver | open-close | PM | 887 | 312 | 2.84 | 575 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| transport | peers | P | 2,249 | 1,708 | 1.32 | 541 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), cap-B (landed), cap-C (not-started) |
| transport | interest-replay | P | 528 | 0 | - | 528 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| transport | rest | unread | 536 | 8 | 67.00 | 528 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| driver | inbound | P | 487 | 0 | - | 487 | rem-U2 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| sessions | lease | P | 452 | 47 | 9.62 | 405 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| sessions | residue | P | 374 | 0 | - | 374 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| driver | residue | P | 371 | 0 | - | 371 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| driver | transport | P | 370 | 0 | - | 370 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started) |
| sessions | links | PM | 309 | 0 | - | 309 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| transport | links | PM | 315 | 10 | 31.50 | 305 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| transport | transport | P | 6,475 | 6,176 | 1.05 | 299 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started) |
| transport | lease | P | 916 | 647 | 1.42 | 269 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| sessions | multicast | W | 164 | 0 | - | 164 | D2-left (landed), img-S2 (folded), left-reread (not-started) |
| driver | declare | PM | 112 | 0 | - | 112 | rem-P4 (withdrawn), abi-6a-1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| driver | query | P | 212 | 112 | 1.89 | 100 | S4-query (not-started), irb-R1 (landed), D3-left (folded), D9-left (withdrawn) |
| driver | interest-replay | P | 95 | 0 | - | 95 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| driver | payload | P | 21 | 0 | - | 21 | irb-R2 (not-started), D3-left (folded) |
| transport | residue | P | 21 | 0 | - | 21 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| driver | matching | P | 8 | 0 | - | 8 | D4-left (withdrawn), D9-left (withdrawn), left-matching (not-started) |
| transport | declare | PM | 7 | 0 | - | 7 | rem-P4 (withdrawn), abi-6a-1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| driver | lease | P | 234 | 232 | 1.01 | 2 | S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| driver | tasks | P | 0 | 15 | 0.00 | -15 | rem-P7 (folded), irb-R1 (landed), D6-left (withdrawn), left-platform (not-started) |
| sessions | platform | P | 74 | 92 | 0.80 | -18 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| transport | text | P | 0 | 37 | 0.00 | -37 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), left-text (not-started) |
| sessions | scouting | P | 0 | 104 | 0.00 | -104 | img-S10 (folded), left-scouting (not-started) |
| transport | multicast | W | 0 | 220 | 0.00 | -220 | D2-left (landed), img-S2 (folded), left-reread (not-started) |
| sessions | advanced | W | 0 | 224 | 0.00 | -224 | abi-6a-1d (landed), img-S9 (folded), cap-D (landed), cap-C (not-started), left-advanced (not-started) |
| transport | open-close | PM | 12 | 274 | 0.04 | -262 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| sessions | liveliness | P | 0 | 382 | 0.00 | -382 | irb-R1 (landed), D3-left (folded) |
| driver | interfaces | P | 0 | 388 | 0.00 | -388 | left-scouting (not-started) |
| transport | read-turn | P | 862 | 1,347 | 0.64 | -485 | rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| sessions | query | P | 437 | 1,174 | 0.37 | -737 | S4-query (not-started), irb-R1 (landed), D3-left (folded), D9-left (withdrawn) |
| sessions | tasks | P | 0 | 1,038 | 0.00 | -1,038 | rem-P7 (folded), irb-R1 (landed), D6-left (withdrawn), left-platform (not-started) |
| sessions | payload | P | 592 | 1,840 | 0.32 | -1,248 | irb-R2 (not-started), D3-left (folded) |
| driver | platform | P | 2,126 | 3,530 | 0.60 | -1,404 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| driver | text | P | 1,222 | 3,751 | 0.33 | -2,529 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), left-text (not-started) |
| sessions | interest-replay | P | 2,629 | 5,824 | 0.45 | -3,195 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| keyexpr | keyexpr | P | 9,139 | 13,490 | 0.68 | -4,351 | kx-C1 (landed), kx-M1 (landed), kx-M2 (not-started) |
| codec | codec | P | 31,025 | 35,440 | 0.88 | -4,415 | img-S8 (folded) |
| language | language | P | 7,156 | 45,028 | 0.16 | -37,872 | - |

## pico-peer-coop

Read at `f4a5cf0e13` on 2026-12-10, zenoh-pico `6a881c21dad1`.

The image: wz 260,364 B against zenoh-pico 180,663 B (1.44); at 1.0 wz is 180,663 B, 79,701 B less.

Over zenoh-pico in its losing cells: 132,707 B. The steps still to land that name this case estimate 2,286 to 10,519 B.

| area | family | kind | wz | pico | ratio | over | steps |
|---|---|---|---:|---:|---:|---:|---|
| sessions | declare | PM | 24,737 | 4,763 | 5.19 | 19,974 | rem-P4 (withdrawn), abi-6a-1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| doors | doors | PM | 36,684 | 19,616 | 1.87 | 17,068 | edge-DR3 (landed), edge-DR3b (not-started), edge-DR4 (landed), edge-DK1 (withdrawn), D3-left (folded), img-S3 (folded), left-doors (not-started) |
| sessions | publish-tx | P | 16,656 | 518 | 32.15 | 16,138 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| sessions | open-close | PM | 14,027 | 2,688 | 5.22 | 11,339 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| sessions | read-turn | P | 10,021 | 0 | - | 10,021 | rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), pp-F5 (not-started), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| driver | read-turn | P | 10,066 | 953 | 10.56 | 9,113 | rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), pp-F5 (not-started), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| driver | peers | P | 8,610 | 561 | 15.35 | 8,049 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), B1c (withdrawn), census-A1p (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| sessions | peers | P | 6,572 | 2,700 | 2.43 | 3,872 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), B1c (withdrawn), census-A1p (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| sessions | text | P | 3,839 | 0 | - | 3,839 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), left-text (not-started) |
| transport | inbound | P | 3,752 | 0 | - | 3,752 | rem-U2 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| driver | links | PM | 9,481 | 6,263 | 1.51 | 3,218 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| driver | scouting | P | 2,783 | 4 | 695.75 | 2,779 | B1b (withdrawn), B1b2 (landed), edge-SW1 (landed), edge-SW2 (landed), img-S10 (folded), left-scouting (not-started) |
| sessions | scouting | P | 4,613 | 2,597 | 1.78 | 2,016 | B1b (withdrawn), B1b2 (landed), edge-SW1 (landed), edge-SW2 (landed), img-S10 (folded), left-scouting (not-started) |
| sessions | inbound | P | 4,764 | 2,903 | 1.64 | 1,861 | rem-U2 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| driver | publish-tx | P | 1,821 | 254 | 7.17 | 1,567 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| driver | interfaces | P | 1,761 | 388 | 4.54 | 1,373 | B1b2 (landed), edge-SW2 (landed), left-scouting (not-started) |
| heap | heap | M | 2,886 | 1,521 | 1.90 | 1,365 | D5-left (landed), img-S5 (folded), left-heap (not-started) |
| driver | rest | unread | 1,409 | 48 | 29.35 | 1,361 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| sessions | transport | P | 1,356 | 28 | 48.43 | 1,328 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started) |
| sessions | matching | P | 3,999 | 2,848 | 1.40 | 1,151 | D4-left (withdrawn), D9-left (withdrawn), left-matching (not-started) |
| sessions | sieve | W | 1,127 | 0 | - | 1,127 | sieve-W (landed), left-reread (not-started) |
| driver | open-close | PM | 1,345 | 312 | 4.31 | 1,033 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| transport | transport | P | 7,568 | 6,548 | 1.16 | 1,020 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started) |
| transport | publish-tx | P | 4,403 | 3,524 | 1.25 | 879 | rem-P3 (folded), S3-1 (folded), S3-2 (folded), S3-1a (folded), S3-1b (folded), S3-1c (folded), S3-5 (landed), S3-5b (not-started), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), e2d-T2-5 (landed), pp-F2 (landed), cap-A (landed), cap-B (landed), cap-E (not-started) |
| sessions | lease | P | 852 | 57 | 14.95 | 795 | B1d (withdrawn), S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| driver | residue | P | 781 | 0 | - | 781 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| sessions | residue | P | 751 | 0 | - | 751 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| transport | platform | P | 707 | 0 | - | 707 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| sessions | rest | unread | 1,379 | 716 | 1.93 | 663 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| transport | rest | unread | 568 | 20 | 28.40 | 548 | rem-P8 (withdrawn), S4-rest (not-started), D8-left (landed), img-S7 (folded), cap-D (landed), cap-F (not-started) |
| transport | interest-replay | P | 531 | 0 | - | 531 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| driver | inbound | P | 470 | 0 | - | 470 | rem-U2 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| sessions | links | PM | 468 | 0 | - | 468 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| driver | query | P | 543 | 112 | 4.85 | 431 | S4-query (not-started), irb-R1 (landed), D3-left (folded), D9-left (withdrawn) |
| driver | transport | P | 414 | 22 | 18.82 | 392 | S3-1c (folded), S3-5 (landed), S3-5b (not-started), D1-left (landed), left-read (not-started) |
| transport | links | PM | 316 | 10 | 31.60 | 306 | rem-P3 (folded), abi-6a-2 (landed), rem-E5 (landed), rem-E6 (landed), site-W1 (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S3-2 (folded), S3-5 (landed), S3-5b (not-started), edge-LK1 (withdrawn), edge-LK3 (landed), edge-LK3a (withdrawn), edge-LK2 (folded), ltx-S5 (landed), ltx-R1 (landed), ltx-R2 (landed), ltx-R3 (folded), ltx-R4 (landed), ltx-R5 (landed), ltx-S5r (not-started), drv-F1 (landed), img-S10 (folded) |
| driver | interest-replay | P | 174 | 0 | - | 174 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| sessions | multicast | W | 164 | 0 | - | 164 | D2-left (landed), img-S2 (folded), left-reread (not-started) |
| transport | scouting | P | 147 | 0 | - | 147 | B1b (withdrawn), B1b2 (landed), edge-SW1 (landed), edge-SW2 (landed), img-S10 (folded), left-scouting (not-started) |
| driver | declare | PM | 79 | 0 | - | 79 | rem-P4 (withdrawn), abi-6a-1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| driver | payload | P | 21 | 0 | - | 21 | irb-R2 (not-started), D3-left (folded) |
| transport | residue | P | 21 | 0 | - | 21 | rem-P8 (withdrawn), irb-R2 (not-started), D8-left (landed), img-S7 (folded), img-S11 (folded) |
| driver | matching | P | 8 | 0 | - | 8 | D4-left (withdrawn), D9-left (withdrawn), left-matching (not-started) |
| transport | declare | PM | 7 | 0 | - | 7 | rem-P4 (withdrawn), abi-6a-1 (landed), rem-U2 (landed), rem-P6 (not-started), S2-0 (landed), S2-1 (landed), S2-3 (not-started), S2-3a (landed), S2-3a2 (not-started), S2-4 (landed), irb-R2 (not-started), D3-left (folded), D4-left (withdrawn), D9-left (withdrawn), img-S4 (folded), cap-F (not-started) |
| driver | lease | P | 343 | 347 | 0.99 | -4 | B1d (withdrawn), S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| driver | tasks | P | 0 | 15 | 0.00 | -15 | rem-P7 (folded), irb-R1 (landed), D6-left (withdrawn), left-platform (not-started) |
| sessions | platform | P | 74 | 92 | 0.80 | -18 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| transport | text | P | 0 | 37 | 0.00 | -37 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), left-text (not-started) |
| transport | peers | P | 2,845 | 2,892 | 0.98 | -47 | cfg-L1 (not-started), rem-P8 (withdrawn), B1a (landed), B1c (withdrawn), census-A1p (landed), S1R-1 (withdrawn), S1R-2 (landed), S1R-4 (landed), S1R-6 (landed), S1R-7 (landed), S1R-8 (landed), e2d-T2-3 (landed), e2d-T2-4 (withdrawn), e2d-T2-5 (landed), pp-F2 (landed), cap-B (landed), cap-C (not-started) |
| transport | lease | P | 856 | 948 | 0.90 | -92 | B1d (withdrawn), S1-4 (landed), S1R-9 (landed), left-lease (not-started) |
| transport | open-close | PM | 139 | 274 | 0.51 | -135 | rem-P5 (landed), abi-6a-1 (landed), abi-6a-1d (landed), abi-6a-2 (landed), rem-P5b (landed), rem-E1 (landed), rem-E2 (landed), rem-E5 (landed), cfg-L1 (not-started), B1a (landed), edge-LK1 (withdrawn), irb-R2 (not-started), D5-left (landed), img-S5 (folded) |
| transport | multicast | W | 0 | 220 | 0.00 | -220 | D2-left (landed), img-S2 (folded), left-reread (not-started) |
| sessions | advanced | W | 0 | 224 | 0.00 | -224 | abi-6a-1d (landed), img-S9 (folded), cap-D (landed), cap-C (not-started), left-advanced (not-started) |
| sessions | liveliness | P | 0 | 382 | 0.00 | -382 | irb-R1 (landed), D3-left (folded) |
| sessions | query | P | 514 | 1,174 | 0.44 | -660 | S4-query (not-started), irb-R1 (landed), D3-left (folded), D9-left (withdrawn) |
| transport | read-turn | P | 1,392 | 2,390 | 0.58 | -998 | rem-E5 (landed), rem-P7 (folded), B1a (landed), S1-1 (withdrawn), S1-2 (withdrawn), S1-3 (withdrawn), S1R-2 (landed), S1R-3 (landed), S1R-4 (landed), S1R-5 (landed), edge-LK3 (landed), edge-LK3a (withdrawn), pp-F5 (not-started), irb-R1 (landed), D1-left (landed), img-S1 (folded), left-read (not-started) |
| sessions | tasks | P | 0 | 1,038 | 0.00 | -1,038 | rem-P7 (folded), irb-R1 (landed), D6-left (withdrawn), left-platform (not-started) |
| driver | platform | P | 2,370 | 3,530 | 0.67 | -1,160 | drv-F2 (withdrawn), irb-R1 (landed), D6-left (withdrawn), img-S6 (folded), left-platform (not-started) |
| sessions | payload | P | 592 | 1,840 | 0.32 | -1,248 | irb-R2 (not-started), D3-left (folded) |
| driver | text | P | 1,434 | 3,751 | 0.38 | -2,317 | rem-P5 (landed), rem-E4 (landed), img-S10 (folded), left-text (not-started) |
| codec | codec | P | 33,174 | 35,547 | 0.93 | -2,373 | img-S8 (folded) |
| sessions | interest-replay | P | 3,004 | 5,824 | 0.52 | -2,820 | rem-P6 (not-started), S2-0 (landed), S2-2 (landed), S2-4 (landed), D4-left (withdrawn), img-S4 (folded) |
| keyexpr | keyexpr | P | 9,149 | 13,490 | 0.68 | -4,341 | kx-C1 (landed), kx-M1 (landed), kx-M2 (not-started) |
| language | language | P | 11,797 | 46,674 | 0.25 | -34,877 | - |

## Steps

| step | status | families | cases | estimate | measured | design | owner |
|---|---|---|---|---:|---|---|---|
| AX-2a: the reader's debts one log, written by one writer | landed `9ee63bccc2` | query, inbound | pico-api-coop-nostd | 3,000 to 5,000 | pico-api-coop-nostd=-1976 | [readings/api-twin-over-peer.md 4.2](readings/api-twin-over-peer.md) | sizeget2-1210 |
| AX-4g: a get's request sent after its take by the put's walk of the faces | landed `d8e5b24443` | query | pico-api-coop-nostd | 700 to 1,300 | - | [readings/api-twin-over-peer.md 4.4](readings/api-twin-over-peer.md) | perfget |
| B1a: one body for each piece of the read turn and the open made in two or more | landed `375a0a71bc` | read-turn, open-close, peers | pico-peer-coop, pico-api-coop-nostd, pico-client-coop-nostd, pico-client-coop-nostd-on-use | - | pico-peer-coop=-332, pico-api-coop-nostd=-647, pico-client-coop-nostd=+323, pico-client-coop-nostd-on-use=+349 | [steps/b1-read-turn.md 4](steps/b1-read-turn.md) | size |
| B1b2: the lookup one call of the stepped scout z_scout uses | landed `bdcf494226` | scouting, interfaces | pico-peer-coop, pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-815, pico-client-coop-nostd=+0 | [steps/b1-read-turn.md 8](steps/b1-read-turn.md) | size |
| D1-left: the receive: one reader a session, one dispatch: the steps its design's state still leaves | landed `ecd184278a` | read-turn, inbound, transport | * | 2,000 to 5,000 | pico-api-coop-nostd=-255, pico-client-coop-nostd=+0 | [docs/design/receive-one-reader.md 8.9](../design/receive-one-reader.md) | sized-1210 |
| D1.5c: the read of a face by one reader where the build has one thread | landed `9758b5408a` | read-turn, inbound | pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-973, pico-client-coop-nostd=+140 | [docs/design/receive-one-reader.md 8](../design/receive-one-reader.md) | d1 |
| D2-left: multicast the session's one transport: the steps its design's state still leaves | landed `5e1bad6ecd` | multicast | * | 1,100 to 2,500 | - | [docs/design/d2-multicast-one-transport.md 8.3](../design/d2-multicast-one-transport.md) | sized-1210 |
| D5-left: the open a layout the build writes: the steps its design's state still leaves | landed `6f27e81dfe` | open-close, heap | * | 0 to 2,500 | pico-api-coop-nostd=-4311, pico-client-coop-nostd=-1466 | [docs/design/d5-build-time-open.md 9](../design/d5-build-time-open.md) | sized-1210 |
| D7-G1a: declarations laid out over the one layout | landed `42265c66dc` | codec | pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-500, pico-client-coop-nostd=-448 | [docs/design/d7-one-body-helpers.md](../design/d7-one-body-helpers.md) | d7 |
| D7-G1b: each declaration laid out from the codec's parts | landed `c88bec1f0c` | codec | pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-1100, pico-client-coop-nostd=-880 | [docs/design/d7-one-body-helpers.md](../design/d7-one-body-helpers.md) | d7 |
| D7-G1c: a declaration laid out where it is composed | landed `37cdc37bfc` | codec | pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-176, pico-client-coop-nostd=-96 | [docs/design/d7-one-body-helpers.md](../design/d7-one-body-helpers.md) | d7 |
| D7-G3: the interest and the response final laid out from their parts | landed `19b52e9732` | codec | pico-api-coop-nostd, pico-client-coop-nostd | 100 to 170 | pico-api-coop-nostd=-234, pico-client-coop-nostd=-152 | [docs/design/d7-one-body-helpers.md 12.8](../design/d7-one-body-helpers.md) | sz-get |
| D7-R1: a read's entries kept in its record in place | landed `fa6074742a` | codec | pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-1504, pico-client-coop-nostd=-112 | [docs/design/d7-one-body-helpers.md](../design/d7-one-body-helpers.md) | d7 |
| D8-left: the language's residue: bounds, cells, drops, panics: the steps its design's state still leaves | landed `187eb0f363` | residue, rest | * | 0 to 5,383 | pico-api-coop-nostd=-635, pico-client-coop-nostd=+0 | [docs/design/d8-rust-residue.md 7](../design/d8-rust-residue.md) | sized-1210 |
| GK2: a group's look, step, telling and replies the Group arm of S1R-4's row turn | landed `a1604596ef` | multicast | pico-api-coop-nostd | 2,300 to 3,600 | pico-api-coop-nostd=-621 | [steps/group-face-kind.md 7](steps/group-face-kind.md) | group1-1212 |
| GK2c: a group's look in the order of a face's: its send place before the session's lock | landed `364e8205ac` | multicast | pico-api-coop-nostd | - | pico-api-coop-nostd=-215 | [steps/group-face-kind.md 7](steps/group-face-kind.md) | group1-1212 |
| GK3: the facts of a group's join written where they lie in its row | landed `b4b90114be` | multicast | pico-api-coop-nostd | 800 to 1,500 | pico-api-coop-nostd=-295 | [steps/group-face-kind.md 7](steps/group-face-kind.md) | group1-1212 |
| GK3c: a group's transmit state written field by field, for the MCU images | landed `5914e8f26d` | multicast | pico-api-coop-nostd | - | pico-api-coop-nostd=+0 | [steps/group-face-kind.md 7](steps/group-face-kind.md) | group1-1212 |
| GK4: a member's owed answer an OwedAnswer as a link's, in the row's cells | landed `9a33d7965b` | multicast | pico-api-coop-nostd | 400 to 800 | pico-api-coop-nostd=-1159 | [steps/group-face-kind.md 7](steps/group-face-kind.md) | group1-1212 |
| GK5a: a group's link life: a group lost once joined backs off to the redial, one event of the machine | landed `34faa837a9` | multicast | pico-api-coop-nostd | 0 | - | [steps/group-face-kind.md 7](steps/group-face-kind.md) | group1-1212 |
| GK5b: a group's join, its open's refusals and its end judged by its row's life, not by its own upkeep | landed `aef45385e3` | multicast | pico-api-coop-nostd | 800 to 1,800 | - | [steps/group-face-kind.md 7](steps/group-face-kind.md) | group1-1212 |
| GK5c: a group's row turned by the row's one turn, its look and step a face row's | landed `6962fa0d4f` | multicast | pico-api-coop-nostd | 700 to 1,200 | - | [steps/group-face-kind.md 7](steps/group-face-kind.md) | group1-1212 |
| GKN-1: a group's open read against zenoh-pico's by line: one selector, no copies | landed `7a1596e898` | multicast | pico-api-coop-nostd | 400 to 700 | - | [steps/group-face-kind.md 6.2](steps/group-face-kind.md) | group1-1212 |
| GKN-2: the group step read against zenoh-pico's receive and lease by line | landed `05f546ee24` | multicast | pico-api-coop-nostd | 1,600 to 2,100 | - | [steps/group-face-kind.md 6.2](steps/group-face-kind.md) | group1-1212 |
| GKN-3: an endpoint's key=value span walked by one body for every reader | landed `f3b5703905` | multicast | pico-api-coop-nostd | 100 to 300 | pico-api-coop-nostd=-158 | [steps/group-face-kind.md 6.2](steps/group-face-kind.md) | group1-1212 |
| LR-1: a find, a handle's step and a hold's let-go one body each, called where no message passes | landed `I2a70c799fb5` | read-turn, inbound, transport, query, declare, open-close | pico-api-coop-nostd | 1,100 to 5,600 | pico-api-coop-nostd=-5144 | [docs/design/d6-one-lock.md 14.4](../design/d6-one-lock.md) | a27f |
| S1-4: one bound of the dues: the engine's bounds over the core's due words the core's alone | landed `7d23c1ac22` | lease | * | 150 to 300 | - | [steps/s1-link-life-owner.md 7](steps/s1-link-life-owner.md) | sz-dleft-1210 |
| S1R-2: one reader and one dialler of a face's link, the supervisor's | landed `8fa2d7438b` | peers, read-turn | * | 100 to 300 | - | [steps/s1-link-life-owner.md 8.4](steps/s1-link-life-owner.md) | s1life-1212 |
| S1R-3: one trait between the life and its I/O | landed `8fa2d7438b` | read-turn | * | 50 to 250 | - | [steps/s1-link-life-owner.md 8.4](steps/s1-link-life-owner.md) | s1life-1212 |
| S1R-4: one look at a face's life, its place reached once after it | landed `6f784c65fd` | read-turn, peers | * | 300 to 800 | pico-client-coop-nostd=-48, pico-api-coop-nostd=-235 | [steps/s1-link-life-owner.md 8.9](steps/s1-link-life-owner.md) | s1life-1212 |
| S1R-5: one wait, a face's next look read once as its row's due | landed `0c68c9e083` | read-turn | * | 300 to 900 | pico-client-coop-nostd=-399, pico-api-coop-nostd=-961 | [steps/s1-link-life-owner.md 8.9](steps/s1-link-life-owner.md) | s1life-1212 |
| S1R-6: one owner of a port's life, the supervisor | landed `6226aaedeb` | peers | * | 300 to 700 | - | [steps/s1-link-life-owner.md 8.12](steps/s1-link-life-owner.md) | s1life-1212 |
| S1R-7: one body of a face dialled beside, its start told by the look | landed `a85a972a5f` | peers | * | 50 to 200 | - | [steps/s1-link-life-owner.md 8.14](steps/s1-link-life-owner.md) | s1life-1212 |
| S1R-8: the session's end is the life's Close to each face | landed `f2e47d14a0` | peers | * | 400 to 800 | - | [steps/s1-link-life-owner.md 8.9](steps/s1-link-life-owner.md) | s1life-1212 |
| S1R-9: one writer of a link's due, the timers' step | landed `8b8d1d307a` | lease | * | 300 to 600 | - | [steps/s1-link-life-owner.md 8.13](steps/s1-link-life-owner.md) | s1life-1212 |
| S2-0: the told bits and write_owed for the send lock's build | landed `691b3ee9fc` | declare, interest-replay | * | - | - | [steps/s2-s3-declare-and-put.md 3.3](steps/s2-s3-declare-and-put.md) | nr-tests |
| S2-1: every declaration told through the one writer | landed `dd35632ac9` | declare | * | - | - | [steps/s2-s3-declare-and-put.md 3.3](steps/s2-s3-declare-and-put.md) | perfdecl |
| S2-2: a link's coming up is the writer from an empty told | landed `dd35632ac9` | interest-replay | * | - | - | [steps/s2-s3-declare-and-put.md 3.3](steps/s2-s3-declare-and-put.md) | perfdecl |
| S2-3a: a declaration's key step, admission and row made by one body of the tables | landed `935ae0eedb` | declare | * | - | - | [steps/s2-one-declaration-writer.md 6](steps/s2-one-declaration-writer.md) | s2decl |
| S2-4: the told writer in one step: one body of what a face is owed | landed `85c15c430e` | declare, interest-replay | * | 2,500 to 4,500 | - | [steps/s2-s3-declare-and-put.md 3.3](steps/s2-s3-declare-and-put.md) | perfdecl |
| S3-1e: a send's wait for room is one walk of the lines and one hold of the links | landed `69c9991abb` | publish-tx | pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-1454, pico-client-coop-nostd=-30 | [steps/s3-1-one-put-record.md 7](steps/s3-1-one-put-record.md) | perfput |
| S3-5: a put is one walk of its links: decided once, each face sent by one body | landed `ac00d513fe` | publish-tx, transport, links | * | 7,398 to 18,830 | - | [steps/s3-5-one-walk-of-a-put.md 3](steps/s3-5-one-walk-of-a-put.md) | put-walk |
| abi-6a-1: the ABI's places the facade's own tables, none of them the engine's | landed `cdb33353a0` | open-close, declare | * | - | - | [docs/design/abi-places-at-the-facade.md 8](../design/abi-places-at-the-facade.md) | sessionsback |
| abi-6a-1d: the advanced caches' memory lent by the layer that keeps it | landed `3e14e6fc53` | open-close, advanced | * | - | - | [docs/design/abi-places-at-the-facade.md 3.6](../design/abi-places-at-the-facade.md) | sessionsback |
| abi-6a-2: the links' records lent by the transport's own layer | landed `a3ea3e00e2` | open-close, links | * | - | - | [docs/design/abi-places-at-the-facade.md 5](../design/abi-places-at-the-facade.md) | sessionsback |
| cap-A: the write doors' options read by one body: 6,052 B of the release DLL | landed `I68ee0cff889` | publish-tx | * | - | pico-client-coop-nostd=+0, pico-api-coop-nostd=-16 | [win-budget/release-dll-capabilities-2026-12-14.md 2](win-budget/release-dll-capabilities-2026-12-14.md) | ship-caps-1216 |
| cap-B: the faces a put goes to picked in one place, its gates asked there: 3,458 B of the release DLL | landed `I724c6320c21` | publish-tx, peers | * | - | pico-client-coop-nostd=+0, pico-api-coop-nostd=+0 | [win-budget/release-dll-capabilities-2026-12-14.md 2](win-budget/release-dll-capabilities-2026-12-14.md) | ship-caps-1216 |
| cap-D: the subscriber's gate watches faces by their rows, and a key dictionary is judged once: 5,225 B of the release DLL | landed `I3ada41b6023` | advanced, rest | * | - | pico-client-coop-nostd=+0, pico-api-coop-nostd=+0 | [win-budget/release-dll-capabilities-2026-12-14.md 2](win-budget/release-dll-capabilities-2026-12-14.md) | ship-caps-1216 |
| census-A1p: each port kept at its row of one table | landed `a6f3a3ab95` | peers | pico-peer-coop, pico-api-coop-nostd | - | pico-peer-coop=-192, pico-api-coop-nostd=-41 | [readings/work-census-sessions-driver.md 2](readings/work-census-sessions-driver.md) | size |
| close-D1: a table of one face closes its link by the link's own end | landed `b55447ee5a` | peers, open-close | pico-client-coop-nostd | 250 to 450 | pico-client-coop-nostd=-909 | [steps/close-drain.md 3](steps/close-drain.md) | sessionsback |
| codec-C10: cold printed bodies through the runtime's out-of-line forms | landed `08a844299f` | codec | pico-api-coop-nostd | 2,000 to 4,000 | pico-api-coop-nostd=-7851 | [steps/codec-parity.md 11.1](steps/codec-parity.md) | sz-codec-1210 |
| codec-C11: the cold codecs as tables, each printed where its table is larger | landed `0ad8741b6b` | codec | pico-api-coop-nostd | 0 to 5,000 | pico-api-coop-nostd=-13 | [steps/codec-parity.md 11.4](steps/codec-parity.md) | sz-codec-1210 |
| drv-F1: a socket read as its one type where the place names one | landed `ff844ae29d` | links | pico-client-coop-nostd, pico-client-coop-nostd-on-use, pico-peer-coop | 600 to 1,500 | - | [steps/fixed-socket-calls.md 2](steps/fixed-socket-calls.md) | sessionsback |
| e2d-T2-3: a placed link's parts hold its session half, end and handle as fields | landed `07002efb90` | peers | * | 50 to 200 | pico-api-coop-nostd=-43, pico-client-coop-nostd=-151 | [docs/design/e2d-face-site-steps.md 3](../design/e2d-face-site-steps.md) | sizemisc |
| e2d-T2-5: a face's send place keeps no change where none is asked inside a hold of it | landed `6da36ff621` | peers, publish-tx | * | - | pico-api-coop-nostd=+0, pico-client-coop-nostd=-227 | [docs/design/e2d-face-site-steps.md 3](../design/e2d-face-site-steps.md) | sizemisc |
| edge-AV2: a miss listener a row of the place | landed `82e48cb638` | advanced, doors | pico-api-coop-nostd | 1,100 to 1,600 | - | [docs/design/edge-parity-2.md 8.10](../design/edge-parity-2.md) | sz-edge |
| edge-AV3: one admission over the source row | landed `28a7c8feac` | advanced, doors | pico-api-coop-nostd | 1,280 to 1,660 | - | [docs/design/edge-parity-2.md 8.11](../design/edge-parity-2.md) | sz-edge |
| edge-DR1: the get family | landed `a6a6a3f730` | doors | pico-api-coop-nostd | 600 to 1,200 | - | [docs/design/edge-parity-2.md 8.9](../design/edge-parity-2.md) | sz-edge |
| edge-DR2: the reply and the held query | landed `2210b739ba` | doors | pico-api-coop-nostd | 150 to 400 | - | [docs/design/edge-parity-2.md 8.8](../design/edge-parity-2.md) | sz-edge |
| edge-DR3: the filtered entities | landed `545c64bc13` | doors | * | 700 to 1,100 | - | [docs/design/edge-parity-2.md 8.6](../design/edge-parity-2.md) | sz-edge |
| edge-DR4: the write family | landed `aa4a7afc03` | doors | * | 300 to 500 | - | [docs/design/edge-parity-2.md 8.5](../design/edge-parity-2.md) | sz-edge |
| edge-DS1: the kept sample | landed `15fad70a19` | doors | pico-client-coop-nostd, pico-client-coop-nostd-on-use | 400 to 700 | - | [docs/design/edge-parity-2.md 8.4](../design/edge-parity-2.md) | sz-edge |
| edge-LK3: the stream carriage's read | landed `d46970bc0b` | links, read-turn | * | 50 to 80 | - | [steps/stream-read.md 4](steps/stream-read.md) | sessionsback |
| edge-SW1: the hello doors as rows | landed `d71ef680c6` | scouting | pico-api-coop-nostd, pico-peer-coop | 100 to 250 | pico-api-coop-nostd=-14 | [docs/design/edge-parity-2.md 8.3](../design/edge-parity-2.md) | sz-edge |
| edge-SW2: the scout door and the lookup over one delivery | landed `ff79a10176` | scouting, interfaces | pico-api-coop-nostd, pico-peer-coop | 600 to 1,200 | - | [docs/design/edge-parity-2.md 8.12](../design/edge-parity-2.md) | sizeedge2 |
| get-G1: a get's legs owed whole in the issue's first hold | landed `f476c03ca1` | query | pico-api-coop-nostd | 3,500 to 6,000 | pico-api-coop-nostd=-185 | [steps/get-one-life.md 7](steps/get-one-life.md) | size |
| get-G2: settle_leg the one write of a leg's column | landed `1851639c68` | query | pico-api-coop-nostd | 150 to 350 | pico-api-coop-nostd=-722 | [steps/get-one-life.md 8](steps/get-one-life.md) | sz-get |
| get-G3: the one end walk: expiry, hand-out and retirement | landed `9fec812107` | query | pico-api-coop-nostd | 200 to 600 | pico-api-coop-nostd=-1180 | [steps/get-one-life.md 8](steps/get-one-life.md) | sz-get |
| heap-H4: the lookup's place (RAM) | landed `b8137fa8d9` |  | * | - | - | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuram |
| heap-H5: the chain pool by its claimants (RAM) | landed `7cab21edcb` |  | * | - | - | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuram |
| heap-J1: RAM held, heap read and not held (the ruler: no library byte) | landed `ef2ebdbc9a` |  | * | - | pico-api-coop-nostd=+0, pico-client-coop-nostd=+0, pico-client-coop-nostd-on-use=+0, pico-peer-coop=+0 | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuheap |
| heap-J2: one image row: its worst cell's heap plus its static RAM (the ruler) | landed `ef2ebdbc9a` |  | * | - | pico-api-coop-nostd=+0, pico-client-coop-nostd=+0, pico-client-coop-nostd-on-use=+0, pico-peer-coop=+0 | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuheap |
| heap-J3: the hold workload: both libraries under the same promise (the ruler) | landed `47dc99720f` |  | * | - | pico-api-coop-nostd=+0, pico-client-coop-nostd=+0, pico-client-coop-nostd-on-use=+0, pico-peer-coop=+0 | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuheap |
| heap-P1: the region and the image in static storage laid out by the build (RAM) | landed `f67b952aed` |  | * | - | - | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuram |
| heap-T1: a link's transmit slot apart from its receive buffer, a datagram's at its MTU (RAM) | landed `604e5798df` |  | * | - | - | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuram |
| heap-T2: the image's rest row by row, each row derived (RAM) | landed `a2dc6cb74d` |  | * | - | - | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuram |
| heap-T5: the static block of the sessions the program opens (RAM) | landed `85809bbed8` |  | * | - | - | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | mcuram |
| img-S12: build policy: a level for each image in one table, both sides built at it | landed `3e9da54aae` |  | * | - | pico-client-coop-nostd=-9452, pico-api-coop-nostd=-64572 | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | s12-level |
| irb-R1: one unit for the driver's waits, the one conversion at the call that waits | landed `7c35501cf6` | tasks, read-turn, platform, liveliness, query | * | 0 to 1,682 | - | [readings/inlined-runtime-bytes.md 6](readings/inlined-runtime-bytes.md) | sz-dleft-1210 |
| kx-C1: a key's canonical form judged and written in one pass over its bytes | landed `5effac71a9` | keyexpr | pico-api-coop-nostd, pico-client-coop-nostd, pico-client-coop-nostd-on-use, pico-peer-coop | 900 to 1,600 | - | [steps/keyexpr-one-pass.md 3](steps/keyexpr-one-pass.md) | kxsize |
| kx-M1: the three relations over one chunk programme and one chunk comparator | landed `1424d0c3c2` | keyexpr | pico-api-coop-nostd, pico-client-coop-nostd, pico-client-coop-nostd-on-use, pico-peer-coop | 300 to 900 | - | [steps/keyexpr-one-pass.md 4](steps/keyexpr-one-pass.md) | kxsize |
| ltx-R1: the ring's contract on the link driver, its defaults over the slot lend | landed `fcc563de26` | publish-tx, links | * | 0 | - | [docs/design/link-tx-ring.md 4.2](../design/link-tx-ring.md) | sized-gap2-1211 |
| ltx-R2: the send place over the link's one record, its lender and lease gone | landed `1d31473a2f` | publish-tx, links | * | 1,000 to 2,000 | - | [docs/design/link-tx-ring.md 4.2](../design/link-tx-ring.md) | sized-gap2-1211 |
| ltx-R4: the lent transport messages written through the ring | landed `4dc692f645` | publish-tx, links | * | 300 to 600 | - | [docs/design/link-tx-ring.md 4.2](../design/link-tx-ring.md) | sized-gap2-1211 |
| ltx-R5: one thread on one link waits in place, the kept chain behind a feature | landed `88f4610102` | publish-tx, links | * | 600 to 1,000 | - | [docs/design/link-tx-ring.md 4.2](../design/link-tx-ring.md) | sized-gap2-1211 |
| ltx-S5: the session's contract named for the ring, the slot lend deleted | landed `108126ae9d` | publish-tx, links | * | - | - | [docs/design/link-tx-ring.md 4.1](../design/link-tx-ring.md) | sized-gap2-1211 |
| pp-F2: the held operations as one hold and the operation in its caller | landed `0e7e3d1518` | peers, publish-tx | pico-peer-coop, pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-4935, pico-client-coop-nostd=+0 | [steps/peer-proportion.md 9.8](steps/peer-proportion.md) | sz-get |
| rem-E1: an established link's limits and shapes settled from one batch | landed `6c8371d491` | open-close | * | 250 to 350 | - | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-E2: a link's kind asked of it alone, not read out of its whole subject | landed `73b0f97f1d` | open-close | * | 900 to 1,050 | pico-client-coop-nostd=-1069, pico-api-coop-nostd=-1095 | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-E3: a wait told to no link ends where it is made, a socket's ends written where it keeps them | landed `b05770a954` | read-turn, links | pico-client-coop-nostd | 200 to 400 | - | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-E4: an endpoint's metadata span read in one walk of its pairs | landed `03865bb1c4` | text | * | 100 to 250 | - | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-E5: a body both looks inlined made once, an address's room zeroed by one body | landed `e32afb88b5` | read-turn, open-close, links | * | 150 to 250 | - | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-E6: a socket's failure read into the link's fault by one body | landed `3ff9942dcb` | links | * | 150 to 250 | - | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-P1: a declaration crosses two layers: the door hands the ask the row keeps | landed `1254e6cc66` | declare | pico-client-coop-nostd, pico-api-coop-nostd | - | pico-client-coop-nostd=+698, pico-api-coop-nostd=+714 | [docs/design/sessions-remainder.md 4f](../design/sessions-remainder.md) | u-lane |
| rem-P1r: an unbuilt kind refused once, by type, and the row's callback made in one match | landed `ae78dd62fd` | declare | pico-client-coop-nostd, pico-api-coop-nostd | 150 to 300 | pico-client-coop-nostd=-118, pico-api-coop-nostd=-1377 | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-P2: the put's way a fact of its publisher's row, decided where it changes | landed `ca92585465` | publish-tx | pico-client-coop-nostd | - | pico-client-coop-nostd=+6 | [docs/design/sessions-remainder.md 4f](../design/sessions-remainder.md) | u-lane |
| rem-P5: the open a plan of the build, the close a Close per face, one endpoint form | landed `4b7ba0df89` | open-close, text | * | 3,000 to 4,500 | - | [docs/design/sessions-remainder.md 4e](../design/sessions-remainder.md) | sessionsback |
| rem-P5b: each table of the open lent once, over the facade's one lender | landed `0d9ce17e95` | open-close | * | 200 to 400 | - | [docs/design/sessions-remainder.md 4e](../design/sessions-remainder.md) | sessionsback |
| rem-U1: a listener's row read once as it is undeclared | landed `39ed15788d` | declare | pico-client-coop-nostd, pico-api-coop-nostd | 150 to 300 | pico-client-coop-nostd=-359, pico-api-coop-nostd=+38 | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-U2: a row's calls counted on one latch the row keeps, its kind a value | landed `c7e0dd9d13` | declare, inbound | * | 600 to 1,200 | - | [steps/row-latch.md 2](steps/row-latch.md) | sessionsback |
| rem-fold: a refused ask handed back whole into its order, one value let go after the lock | landed `794b3ae193` | declare | pico-client-coop-nostd, pico-api-coop-nostd | 40 to 80 | pico-client-coop-nostd=-110, pico-api-coop-nostd=-311 | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| scout-R1: a scout's window reads each datagram into its table's bytes, its marks at their head | landed `I9e0165744e8` | scouting | pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=+15, pico-client-coop-nostd=+0 | [docs/c-abi-no-heap-pools.md 4.15](../c-abi-no-heap-pools.md) | dllheap-1212 |
| sieve-W: the sieve a capability of its own, off in the zenoh-pico preset | landed `0fd22e4b9e` | sieve | * | - | pico-api-coop-nostd=-2018, pico-client-coop-nostd=-2009 | [steps/handshake-sieve.md 2](steps/handshake-sieve.md) | sizemisc |
| site-R1: each step's sink handed the row the turn found, not finding it again by its place | landed `I79ff0f8eff7` | read-turn, inbound, query | pico-api-coop-nostd, pico-client-coop-nostd | - | pico-api-coop-nostd=-1088, pico-client-coop-nostd=+0 | [steps/face-site-lends.md 4](steps/face-site-lends.md) | cp-f2 |
| site-W1: the take of a face site's waker in one body, its look inline | landed `68e748e864` | links | pico-client-coop-nostd, pico-client-coop-nostd-on-use, pico-peer-coop, pico-api-coop-nostd | 150 to 350 | pico-client-coop-nostd=-286, pico-client-coop-nostd-on-use=-258, pico-peer-coop=-245, pico-api-coop-nostd=-118 | [steps/face-site-lends.md 2](steps/face-site-lends.md) | sessionsback |
| text-1: an address, a row's texts, a span's pairs and an asking socket one body each | landed `I8d455598389` | text, scouting, interfaces | pico-client-coop-nostd, pico-api-coop-nostd | - | pico-client-coop-nostd=-16, pico-api-coop-nostd=-1680 | [steps/step-choice.md 4](steps/step-choice.md) | a27f |
| codec-C6: the readers and consumers read the entries the view keeps | branch `sz-codec-c6-1210` | codec, inbound | pico-api-coop-nostd, pico-client-coop-nostd | 1,000 to 2,500 | - | [steps/codec-parity.md 11.5](steps/codec-parity.md) | sz-codec-1210 |
| codec-C9: the admission rule as document data, judged by the scan | branch `sz-codec-c6-1210` | codec | pico-api-coop-nostd | 500 to 3,000 | - | [steps/codec-parity.md 11.4](steps/codec-parity.md) | sz-codec-1210 |
| AX-2b: one form a message: the codec's view the only reader, the layout the only writer | not-started | query, codec | pico-api-coop-nostd | 2,000 to 4,000 | - | [readings/api-twin-over-peer.md 4.2](readings/api-twin-over-peer.md) | sz-codec-1210 |
| GKN-4: a group's transmit state framed by the link's one framer | not-started | multicast | pico-api-coop-nostd | 1,500 to 2,400 | - | [steps/group-face-kind.md 6.1](steps/group-face-kind.md) | size |
| GKN-5: the member table as zenoh-pico's peer list, the groups laid by the plan | not-started | multicast | pico-api-coop-nostd | 1,000 to 2,900 | - | [steps/group-face-kind.md 6.1](steps/group-face-kind.md) | size |
| LR-6: the finds and walks of a face's row that LR-1 left in line, where no message passes | not-started | read-turn, inbound, transport, query, declare, open-close | pico-api-coop-nostd | 250 to 1,270 | - | [docs/design/d6-one-lock.md 14.4](../design/d6-one-lock.md) | a27f |
| S2-3: the declaration's step in the core, one body | not-started | declare | * | - | - | [steps/s2-s3-declare-and-put.md 3.3](steps/s2-s3-declare-and-put.md) | perfdecl |
| S2-3a2: a declaration's take-back in the core with the undeclaration, one body | not-started | declare | * | - | - | [steps/s2-one-declaration-writer.md 6](steps/s2-one-declaration-writer.md) | s2decl |
| S3-5b: a put's face sent by one body of the session core, and the bodies section 4 lists deleted | not-started `put-one-walk-1214` | publish-tx, transport, links | * | 1,236 to 1,688 | - | [steps/s3-5-one-walk-of-a-put.md 4](steps/s3-5-one-walk-of-a-put.md) | a731 |
| S4-liveliness: the driver's liveliness bodies above zenoh-pico's, walked by body past irb-R1 | not-started | liveliness | pico-api-coop-nostd | - | - | [readings/inlined-runtime-bytes.md 6](readings/inlined-runtime-bytes.md) | s4-layerwalk |
| S4-query: the driver's query bodies above zenoh-pico's, walked by body past irb-R1 | not-started | query | pico-client-coop-nostd, pico-client-coop-nostd-on-use, pico-peer-coop | - | - | [readings/inlined-runtime-bytes.md 6](readings/inlined-runtime-bytes.md) | s4-layerwalk |
| S4-rest: the rest of the sessions, transport and driver layers, walked by body past D8-left | not-started | rest | pico-api-coop-nostd, pico-client-coop-nostd, pico-client-coop-nostd-on-use, pico-peer-coop | - | - | [docs/design/d8-rust-residue.md 7](../design/d8-rust-residue.md) | s4-layerwalk |
| cap-C: a publisher's gate kept on the face's record: 1,865 B of the release DLL | not-started | advanced, peers | * | - | - | [win-budget/release-dll-capabilities-2026-12-14.md 2](win-budget/release-dll-capabilities-2026-12-14.md) | ship-caps-1216 |
| cap-E: a put to a set of nodes sent by the ordinary send: 8,090 B of the release DLL | not-started | publish-tx | * | - | - | [win-budget/release-dll-capabilities-2026-12-14.md 2](win-budget/release-dll-capabilities-2026-12-14.md) | ship-caps-1216 |
| cap-F: the document's lists of rows read by one body, and a key named on a link by one door: 3,883 B of the release DLL | not-started | rest, declare | * | - | - | [win-budget/release-dll-capabilities-2026-12-14.md 2](win-budget/release-dll-capabilities-2026-12-14.md) | ship-caps-1216 |
| cfg-L1: one session config the runtime holds, each link borrowing it | not-started | open-close, peers | * | 250 to 450 | - | [steps/one-session-config.md 2](steps/one-session-config.md) | sessionsback |
| codec-C12: one chain walk per entry type | not-started | codec | pico-api-coop-nostd | 400 to 700 | - | [steps/codec-parity.md 11.1](steps/codec-parity.md) | sz-codec-1210 |
| codec-C8: the network message a peek-byte variant of the record's bodies | not-started | codec | pico-api-coop-nostd | 0 to 700 | - | [steps/codec-parity.md 11.4](steps/codec-parity.md) | sz-codec-1210 |
| edge-DR3b: the querier declared by the declaration's one step, its own body gone | not-started | doors | * | 0 to 366 | - | [docs/design/edge-parity-2.md 8.6](../design/edge-parity-2.md) | a5aed |
| group-turn: a group's step read as a link's, the types it is read through gone: 10,619 B to at most 6,000 | not-started | multicast | pico-api-coop-nostd | 2,300 to 4,619 | - | [steps/group-face-kind.md 7](steps/group-face-kind.md) | a388 |
| irb-R2: a refusal crosses a layer as the code the door answers | not-started | open-close, declare, residue, payload, admin | * | 0 to 3,815 | - | [readings/inlined-runtime-bytes.md 6](readings/inlined-runtime-bytes.md) | sz-dleft-1210 |
| kx-M2: one linear matcher without a chunk bound in place of the walk and the programme | not-started | keyexpr | pico-api-coop-nostd, pico-client-coop-nostd, pico-client-coop-nostd-on-use, pico-peer-coop | - | - | [steps/keyexpr-one-pass.md 4.6](steps/keyexpr-one-pass.md) | kxsize |
| left-advanced: the advanced planes' rows no step reaches, read again and counted by body | not-started | advanced | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| left-doors: the doors area's rows no step reaches, read again and counted by body | not-started | doors | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| left-heap: the heap's rows no step reaches, read again and counted by body | not-started | heap | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| left-lease: the leases' and dues' rows no step reaches, read again and counted by body | not-started | lease | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| left-matching: the write filters' and matching listeners' rows no step reaches, read again and counted by body | not-started | matching | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| left-platform: the platform's, the tasks' and the admin's rows no step reaches, counted by body | not-started | platform, tasks, admin | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| left-read: the read turn's, the inbound's and the transport's rows no step reaches, counted by body | not-started | read-turn, inbound, transport | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | a27f |
| left-reread: the sieve's and the groupless images' group rows, read again after the steps that emptied them | not-started | sieve, multicast | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| left-scouting: the scouting and interface walk's rows no step reaches, read again and counted by body | not-started | scouting, interfaces | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| left-text: the addresses' text rows no step reaches, read again and counted by body | not-started | text | * | - | - | [steps/step-choice.md 3](steps/step-choice.md) | unowned |
| ltx-S5r: the ring's contract renamed and the slot lend's selector folded | not-started | publish-tx, links | * | - | - | [docs/design/link-tx-ring.md 4.1](../design/link-tx-ring.md) | sized-gap2-1211 |
| pp-F5: the look and the wait of many faces | not-started | read-turn | pico-peer-coop | 0 to 3,000 | - | [steps/peer-proportion.md 9.8](steps/peer-proportion.md) | sz-get |
| rem-P6: the tell and the replay one walk over the face rows | not-started | interest-replay, declare | * | 800 to 1,200 | - | [docs/design/sessions-remainder.md 4b](../design/sessions-remainder.md) | u-lane |
| tokio-T9: the tokio runtime's last consumers moved and its crate deleted | not-started |  | * | - | - | [docs/design/tokio-engine-exit.md 3](../design/tokio-engine-exit.md) | tokioexit |
| AX-1: the session's turn bodies carry every plane's arm | folded into rem-P7 | read-turn | pico-api-coop-nostd | - | - | [readings/api-twin-over-peer.md 4.1](readings/api-twin-over-peer.md) | size |
| AX-3: the multicast plane, read and owned | folded into D2-left | multicast | pico-api-coop-nostd | - | - | [readings/api-twin-over-peer.md 4.3](readings/api-twin-over-peer.md) | size |
| AX-4: one write path for every form of a put | folded into S3-1a, rem-P3 | publish-tx | pico-api-coop-nostd | - | - | [readings/api-twin-over-peer.md 4.4](readings/api-twin-over-peer.md) | size |
| D3-left: the engine, port and door layers folded into one call path: the steps its design's state still leaves | folded into irb-R1, irb-R2, D6-left | doors, query, declare, liveliness, payload, admin | * | 0 to 269 | - | [docs/design/d3-one-call-path.md 11.12](../design/d3-one-call-path.md) | sized-1210 |
| D7-R2: consumers read the entry the hook kept | folded into codec-C6 | codec, inbound | pico-api-coop-nostd, pico-client-coop-nostd | - | - | [docs/design/d7-one-body-helpers.md](../design/d7-one-body-helpers.md) | sz-codec-1210 |
| LR-2: the row the two looks stand on found once and lent to the life's duties | folded into LR-1 | read-turn | pico-api-coop-nostd, pico-client-coop-nostd | 400 to 900 | - | [docs/design/d6-one-lock.md 14.4](../design/d6-one-lock.md) | a27f |
| LR-3: a link's facts written where the face keeps them | folded into LR-1 | read-turn | pico-api-coop-nostd | 300 to 700 | - | [docs/design/d6-one-lock.md 14.4](../design/d6-one-lock.md) | a27f |
| LR-4: the batch a session advertises one body | folded into LR-1 | transport, read-turn | pico-api-coop-nostd, pico-client-coop-nostd | 400 to 800 | - | [docs/design/d6-one-lock.md 14.4](../design/d6-one-lock.md) | a27f |
| LR-5: the due jobs taken, the wait's dues read and a link's buffers claimed at one place each | folded into LR-1 | read-turn, links | pico-api-coop-nostd | 500 to 1,000 | - | [docs/design/d6-one-lock.md 14.4](../design/d6-one-lock.md) | a27f |
| S3-1: one walk of the links for a put | folded into S3-1a, S3-1b, S3-1c | publish-tx | * | - | - | [steps/s2-s3-declare-and-put.md 4.2](steps/s2-s3-declare-and-put.md) | size |
| S3-1a: the leg borrows the publication; leg_of names the key alone | folded into S3-1e | publish-tx | * | - | - | [steps/s3-1-one-put-record.md 3](steps/s3-1-one-put-record.md) | perfput |
| S3-1b: the decision is the record | folded into S3-1e | publish-tx | * | - | - | [steps/s3-1-one-put-record.md 3](steps/s3-1-one-put-record.md) | perfput |
| S3-1c: the core's entry for a put read the same way | folded into S3-5 | publish-tx, transport | * | - | pico-api-coop-nostd=-842, pico-client-coop-nostd=-380 | [steps/s3-1-one-put-record.md 3](steps/s3-1-one-put-record.md) | sizes |
| S3-1d: a prepared put's passes after its first are the put's own | folded into S3-1e | publish-tx | pico-api-coop-nostd | - | - | [steps/s3-1-one-put-record.md 6](steps/s3-1-one-put-record.md) | perfput |
| S3-2: one keeper of a frame's room per link | folded into S3-5 | publish-tx, links | * | - | pico-api-coop-nostd=-690, pico-client-coop-nostd=-505 | [steps/s2-s3-declare-and-put.md 4.2](steps/s2-s3-declare-and-put.md) | sizes |
| S3-4: one thread on one link waits on its link, with no passes | folded into ltx-R5 | publish-tx | pico-client-coop-nostd | 1,200 to 2,500 | - | [steps/s2-s3-declare-and-put.md 4.3](steps/s2-s3-declare-and-put.md) | sized-1210 |
| codec-C5: declarations on their arm entries over the one layout | folded into D7-G1a, D7-G1b, D7-G1c | codec | pico-api-coop-nostd | 700 to 1,500 | - | [steps/codec-parity.md 11.1](steps/codec-parity.md) | sz-codec-1210 |
| edge-LK2: the send | folded into ltx-S5 | links, publish-tx | * | - | - | [docs/design/edge-parity-2.md 5](../design/edge-parity-2.md) | edge |
| heap-T3: no 64-bit atomic on the image's path (static RAM) | folded into D6-left |  | * | - | - | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | d6 |
| heap-T4: the open's four small blocks in the image (RAM) | folded into D5-left |  | * | - | - | [steps/mcu-heap-over-pico.md 4](steps/mcu-heap-over-pico.md) | d5 |
| img-S1: the receive and delivery in zenoh-pico's shape | folded into D1-left, D1.5c | read-turn, inbound | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S10: the leaves: links, text, scout | folded into edge-LK1, edge-LK3, edge-SW2, B1b2 | links, scouting, text | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S11: fewer moves, drops and error conversions | folded into D8-left | residue | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S2: multicast the session's one transport | folded into D2-left | multicast | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S3: the engine, port and door layers folded | folded into D3-left | doors | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S4: declarations broadcast once, replayed on an Interest | folded into D4-left, rem-P6 | declare, interest-replay | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S5: the open-time assembly a layout of the build | folded into D5-left, rem-P5 | open-close, heap | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S6: one session lock, out of line | folded into D6-left | platform | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S7: the collections' core not generic | folded into rem-P8 | residue, rest | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S8: one codec write path | folded into codec-C5, codec-C11, D7-G3, D7-G1a, D7-G1b, D7-G1c | codec | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| img-S9: advanced on the L3 primitives | folded into edge-AV2, edge-AV3 | advanced | * | - | - | [readings/whole-image-2026-12-02.md 6](readings/whole-image-2026-12-02.md) | size |
| ltx-R3: the cooperative links answer the ring's contract from their ring | folded into ltx-S5r | publish-tx, links | * | 400 to 900 | - | [docs/design/link-tx-ring.md 4.2](../design/link-tx-ring.md) | sized-gap2-1211 |
| rem-P3: the send place the link's ring: one record of the open batch | folded into ltx-R2 | publish-tx, links | * | 2,000 to 3,000 | - | [docs/design/sessions-remainder.md 4](../design/sessions-remainder.md) | sized-gap2-1211 |
| rem-P7: one read turn: the session's own work due rows of the tasks job | folded into e2d-T2-3, e2d-T2-4, e2d-T2-5 | read-turn, tasks | * | 1,500 to 2,500 | - | [docs/design/sessions-remainder.md 4b](../design/sessions-remainder.md) | sessionsback |
| B1b: the window's loop shared by its two hosts through a helper | withdrawn | scouting | pico-peer-coop, pico-api-coop-nostd | - | pico-peer-coop=+296, pico-api-coop-nostd=+303 | [steps/b1-read-turn.md 7](steps/b1-read-turn.md) | size |
| B1c: the accept a turn of its own over the ports' rows | withdrawn | peers | pico-peer-coop | - | - | [steps/b1-read-turn.md 9](steps/b1-read-turn.md) | size |
| B1d: the dues one walk of one table of deadlines | withdrawn | lease | pico-peer-coop | - | - | [steps/b1-read-turn.md 9](steps/b1-read-turn.md) | size |
| D4-left: declarations once, replayed on an Interest: the steps its design's state still leaves | withdrawn: none is left: D4.1 to D4.5 are on main, read in its code on 2026-12-13 | declare, interest-replay, matching | * | - | - | [docs/design/d4-declarations-once.md 7](../design/d4-declarations-once.md) | perfdecl |
| D6-left: one raw lock and one session monitor: the steps its design's state still leaves | withdrawn: every side lock has a reader outside the session's lock, read one by one on 2026-12-13 | platform, tasks, admin | * | 200 to 800 | - | [docs/design/d6-one-lock.md 13](../design/d6-one-lock.md) | sized-1210 |
| D7-G2: Init and Open laid out over the one layout | withdrawn | codec | pico-api-coop-nostd, pico-client-coop-nostd | - | - | [docs/design/d7-one-body-helpers.md](../design/d7-one-body-helpers.md) | d7 |
| D9-left: the entities one relation, the kind a column: the steps its design's state still leaves | withdrawn: every step of the relation was refused by its own reading (10.2); 10.4's first item went in by another path, the one pin over the entity table (PinReach), and its second stands on D9.1, which 10.2 refused (10.5) | declare, query, matching | * | - | - | [docs/design/d9-entity-relation.md 10.5](../design/d9-entity-relation.md) | sized-1210 |
| S1-1: one read of a face for its life | withdrawn | read-turn, links | * | - | - | [steps/s1-link-life-owner.md 3](steps/s1-link-life-owner.md) | size |
| S1-2: one trait between the life and its I/O | withdrawn | read-turn, links | * | - | - | [steps/s1-link-life-owner.md 3](steps/s1-link-life-owner.md) | size |
| S1-3: a link's end in one body | withdrawn | read-turn, links | * | - | - | [steps/s1-link-life-owner.md 3](steps/s1-link-life-owner.md) | size |
| S1R-1: one value for a face's link: the dial, the made link, the placed link | withdrawn: a link is as large as a handle whatever its dial: a dial in the link grows every link written and every frame that holds one | peers | * | - | - | [steps/s1-link-life-owner.md 8.4](steps/s1-link-life-owner.md) | s1life-1212 |
| drv-F2: a panic's report written as its parts, with no buffer | withdrawn | platform | pico-client-coop-nostd, pico-client-coop-nostd-on-use, pico-peer-coop | - | pico-client-coop-nostd=+184, pico-client-coop-nostd-on-use=+184, pico-peer-coop=+184 | [steps/panic-report-parts.md 6](steps/panic-report-parts.md) | sessionsback |
| e2d-T2-4: what the supervisor keeps the transport state's | withdrawn: the supervisor is one instance in an image and its traits one production impl each, so moving its state into the transport's frees about 0 B (e2-one-read-turn.md 2.2) and takes the layer its tests stand on without the engine; the two calls the transport only passed on to it are gone | peers | * | 0 to 300 | - | [docs/design/e2d-face-site-steps.md 9](../design/e2d-face-site-steps.md) | sizemisc |
| edge-DK1: the key expressions | withdrawn | doors | * | 1,300 to 1,800 | - | [docs/design/edge-parity-2.md 8.7](../design/edge-parity-2.md) | sz-edge |
| edge-LK1: the open from its plan | withdrawn | links, open-close | * | - | pico-client-coop-nostd=+240, pico-api-coop-nostd=+273 | [docs/design/edge-parity-2.md 8.13](../design/edge-parity-2.md) | sz-edge |
| edge-LK3a: the handshake read through as one cold body out of the receive | withdrawn | links, read-turn | * | - | pico-client-coop-nostd=+175, pico-client-coop-nostd-on-use=+178, pico-peer-coop=+365 | [steps/stream-read.md 3](steps/stream-read.md) | sessionsback |
| get-G1b: a get's seven columns one record of each leg's outcome | withdrawn | query | pico-api-coop-nostd | 400 to 900 | pico-api-coop-nostd=+295 | [steps/get-one-life.md 8](steps/get-one-life.md) | sz-get |
| group-final-drop: a group's Request takes a place for its Final as it enters, or is refused there | withdrawn: it already works this way. A Request of a group that finds no row is refused before any callback, and a group's read never stops for room: a Final past its four places is lost to congestion and counted, as upstream's multicast drops on congestion | query, multicast | pico-api-coop-nostd | - | - | [docs/design/reader-stops-for-room.md A group's read is not stopped](../design/reader-stops-for-room.md) | sizeget2-1210 |
| rem-P1b: a declaration's row built in its slot, not moved into it | withdrawn | declare | pico-client-coop-nostd | 100 to 250 | - | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rem-P4: one table of declared keys with an id column and one resolve body | withdrawn: what it names is built: every wire form resolves through one body, and a declared key is found by id in one (section 5, read 2026-12-10) | declare | * | 200 to 800 | - | [docs/design/sessions-remainder.md 4b](../design/sessions-remainder.md) | sessionsback |
| rem-P8: the table core's growth and walks one body per job, generic over no row type | withdrawn: the table core it names takes no row type in any body left: its lines are the typed faces at each call and a row's own write (section 5, read 2026-12-10) | peers, residue, rest | * | 300 to 800 | - | [docs/design/sessions-remainder.md 5](../design/sessions-remainder.md) | sessionsback |
| rx-route: a peer's sample handed by its key's route, not the walk of every row | withdrawn: a route is a second hand beside the walk, which every image keeps: it saved about 67 Ir a received message and grew every image in both designs tried (section 6, closed 2026-12-12) | inbound | pico-client-coop-nostd, pico-api-coop-nostd | - | pico-client-coop-nostd=+1901, pico-api-coop-nostd=+2134 | [readings/rx-sample-cpu-2026-12-11.md 6](readings/rx-sample-cpu-2026-12-11.md) | rxcpu |

## Documents

| document | what it is | replaces |
|---|---|---|
| [readings/api-twin-over-peer.md](readings/api-twin-over-peer.md) | The API twin over the peer: what its planes add, and the excess each adds | - |
| [readings/cases-audit-2026-11-25.md](readings/cases-audit-2026-11-25.md) | every size case of 2026-11-25 and the query plane as the largest feature cause | - |
| [readings/closure-2026-11-30.md](readings/closure-2026-11-30.md) | the bottom-up closure of the bar: per job the bar is parity | - |
| [readings/closure.md](readings/closure.md) | Closure table: every losing or ratcheted cell, the design that owns it, and where it ends | - |
| [readings/floor-contracts-2026-11-25.md](readings/floor-contracts-2026-11-25.md) | the floor of the preset's size by contract, as a design lane read it | - |
| [readings/gap-2026-12-11.md](readings/gap-2026-12-11.md) | The client's gap under the ruler of 2026-12-12: where it is, what grew, and the share no step pays | - |
| [readings/host-size-debt.md](readings/host-size-debt.md) | The pico host libraries against zenoh-pico: where the bytes are | - |
| [readings/inlined-runtime-bytes.md](readings/inlined-runtime-bytes.md) | The language runtime's bytes in wz's areas, by the pattern that writes them | - |
| [readings/justification-2026-12-03.md](readings/justification-2026-12-03.md) | the twin's excess sorted into just cost, stronger contract and structural debt, job by job | - |
| [readings/open-questions.md](readings/open-questions.md) | questions the rows raise that no step answers: the peer reference's query doors, a store reason | - |
| [readings/rx-sample-cpu-2026-12-11.md](readings/rx-sample-cpu-2026-12-11.md) | The CPU a received sample costs, and the two routes built to cut it, measured and closed | - |
| [readings/session-job-closure.md](readings/session-job-closure.md) | The session job read by closure: where wz's 2.75 times is | - |
| [readings/size-closure-ledger.md](readings/size-closure-ledger.md) | Size closure ledger: what grew between the 11-30 base and int-1130b | - |
| [readings/twin-areas.md](readings/twin-areas.md) | The API twin's driver area body by body, and the peer and twin designs' estimates by area (twin-areas) | - |
| [readings/whole-image-2026-12-02.md](readings/whole-image-2026-12-02.md) | the twin and the client by area, job and cause, and the ranked replacements the D lanes took | - |
| [readings/work-census-sessions-driver.md](readings/work-census-sessions-driver.md) | The work of wz's sessions, driver and transport areas, against zenoh-pico's | - |
| [steps/b1-read-turn.md](steps/b1-read-turn.md) | B1: the read turn, read against zenoh-pico's read task | - |
| [steps/close-drain.md](steps/close-drain.md) | a link's close by one path, and the read turn's wait | - |
| [steps/codec-parity.md](steps/codec-parity.md) | Codec parity: the codec job at zenoh-pico's bytes | - |
| [steps/face-site-lends.md](steps/face-site-lends.md) | the key's naming and the site's lends read by line, the waker's take in one body, a step's row handed to its sink | - |
| [steps/fixed-socket-calls.md](steps/fixed-socket-calls.md) | a socket read as its one type where the place names one, with no table between | - |
| [steps/get-one-life.md](steps/get-one-life.md) | One get life: its legs owed at once, one end walk | - |
| [steps/group-face-kind.md](steps/group-face-kind.md) | A multicast group as a face kind of the one L2 and L3: the group engine replaced | - |
| [steps/handshake-sieve.md](steps/handshake-sieve.md) | The handshake sieve: a cell zenoh-pico counts no body for | - |
| [steps/heap-native.md](steps/heap-native.md) | Migration lane heap-native: the storage policy is the storage shape | - |
| [steps/keyexpr-one-pass.md](steps/keyexpr-one-pass.md) | Key expressions: the canonical form in one pass, the three relations over one programme | - |
| [steps/mcu-heap-over-pico.md](steps/mcu-heap-over-pico.md) | MCU heap over zenoh-pico: what each arm holds, and the structure for each term | - |
| [steps/one-session-config.md](steps/one-session-config.md) | cfg-L1: one session config the runtime holds, each link borrowing it | - |
| [steps/panic-report-parts.md](steps/panic-report-parts.md) | a panic's report written as its parts, with no buffer and no formatting state | - |
| [steps/peer-proportion.md](steps/peer-proportion.md) | The peer step in proportion: what it adds over the client, by owner, and the structure that brings it to zenoh-pico's order (peer-proportion) | - |
| [steps/peer-rows.md](steps/peer-rows.md) | Faces as rows of one transport: one body for every face, the state as data (peer-rows) | - |
| [steps/row-latch.md](steps/row-latch.md) | a row's calls counted on one latch the row keeps, its kind a value | - |
| [steps/s1-link-life-owner.md](steps/s1-link-life-owner.md) | S1: one owner of a face's life | - |
| [steps/s11-value-records.md](steps/s11-value-records.md) | S11: a value handed to a callback is one record (lane S11) | - |
| [steps/s2-one-declaration-writer.md](steps/s2-one-declaration-writer.md) | S2 at the level of code: one writer of the declarations | - |
| [steps/s2-s3-declare-and-put.md](steps/s2-s3-declare-and-put.md) | S2 and S3: one writer of the declarations, one walk of a put | - |
| [steps/s3-1-one-put-record.md](steps/s3-1-one-put-record.md) | S3-1 at the level of code: one record of a put | - |
| [steps/s3-5-one-walk-of-a-put.md](steps/s3-5-one-walk-of-a-put.md) | S3-5: a put as one walk of its links, against zenoh-pico's line by line | - |
| [steps/s3-6-put-lane.md](steps/s3-6-put-lane.md) | S3-6: the put lane, a put that writes what its take decided | - |
| [steps/session-row.md](steps/session-row.md) | Migration lane session-row: one session, one row | - |
| [steps/size-steps.md](steps/size-steps.md) | Size steps: the client cases' areas broken into body-level steps, and every cell above 1 after them | - |
| [steps/step-choice.md](steps/step-choice.md) | which size step is taken next: the rule, what the estimates came to, the rows left to no step | - |
| [steps/stream-read.md](steps/stream-read.md) | the stream carriage's read, read by line, and its steps | - |
| [win-budget/codec-scale.md](win-budget/codec-scale.md) | Codec scale: why the wire codec grows with each feature, and the structure that does not | - |
| [win-budget/feature-cells.md](win-budget/feature-cells.md) | Feature cells: the Windows doors over budget, attributed and closed | - |
| [win-budget/heap.md](win-budget/heap.md) | Winning the heap: the shipped preset's open against zenoh-pico | - |
| [win-budget/ir-multicast.md](win-budget/ir-multicast.md) | Winning budget: the multicast data path | - |
| [win-budget/ir-receive.md](win-budget/ir-receive.md) | Winning budget: the Ir of receiving one message | - |
| [win-budget/ir-send-query.md](win-budget/ir-send-query.md) | Instruction budget: send, query, declare, open | - |
| [win-budget/lang-rt.md](win-budget/lang-rt.md) | Size: the language area, what each feature adds to it, and why | - |
| [win-budget/release-dll-2026-11-25.md](win-budget/release-dll-2026-11-25.md) | the shipped DLL by crate and feature, read from its PDB, and its first step | - |
| [win-budget/release-dll-capabilities-2026-12-14.md](win-budget/release-dll-capabilities-2026-12-14.md) | the release DLL by capability, each linked out of it alone, and the six steps that take it back | - |
| [win-budget/rss.md](win-budget/rss.md) | Winning RSS: the resident set of a perf-matrix process against zenoh-pico | - |
| [win-budget/size.md](win-budget/size.md) | Size: where the pico preset's code exceeds zenoh-pico's, and the designs that close it | - |
| [win-budget/std-heap.md](win-budget/std-heap.md) | The std and heap forms: winning the four budgets against zenoh-pico | - |
| [win-budget/text.md](win-budget/text.md) | Text budget: every area at or under zenoh-pico | - |
| [win-budget/win-io-structure.md](win-budget/win-io-structure.md) | Windows I/O structure: the data path that wins every Windows cell | - |
| [win-budget/windows-verdict-2026-11-25.md](win-budget/windows-verdict-2026-11-25.md) | what the Windows rows measured, x86 against x64, and the same-feature rows | - |
