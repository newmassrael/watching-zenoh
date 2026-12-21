# The client's link life as the compiled machine's actions (B16)

Status: design, 2026-11-29.

B16 of `api-twin-budget.md` (the case `pico-client-coop-nostd`, layer L2 of the owner's structure in
`api-twin-budget.md` section 3.0). Its door steps C1 to C3 are built (`OpenSnapshots`,
`PRESET_OPEN` and `declaration_prologue` in `wz-capi-pico`; their reasons are those items' doc
comments). What remains is C4, below; this note holds its plan.

## 1. What of the link's life leaves, and with what

`UnicastLink::input` (`wz-session-core` `link_life.rs`) is the link's life written as a
dispatcher over the machine's events beside the machine's interpreted tables: a match on the
machine's state and the input that chooses the event, with the walk's numbers (the endpoint row,
the dial's stage, the deadlines, the role) held and judged in Rust; `drive` raises the event, the
binding's actions record a duty bit each (`LinkBinding`, `DutyOutbox`), and `carry` reads the
bits back and calls the owner's `FaceIo`. Two moves take it apart, and neither is C4's
alone:

- the decisions: S2 of `sce-seam.md` (section 8) moves the walk's numbers and the choice of the
  event into `unicast_link.scxml`; it needs no SCE change;
- the bodies: with the machine compiled (B1, the follow-up to SCE ADR 0159), a transition's actions
  are its own code, so an action can call the owner's `FaceIo` where it now records a bit.

## 2. Step

| step | layer | what | expected | needs |
|---|---|---|---|---|
| C4 | L2 | the duty bits, `Effects` and `carry`'s dispatch go, the action bodies call `FaceIo` directly, and `input` hands the machine the input; the dispatcher, the binding (`SessionActionsBinding`) and the per-machine runtime copies leave together | priced by line against B1's printed form of `unicast_link` after S2, which SCE produces | S2 (`sce-seam.md` section 8) and B1 (SCE, the bodies) |
