# The Zephyr patch queue

The fixes this workspace carries over the pinned Zephyr tree (`ZEPHYR_REF` of
deploy/zephyr.pin): a defect of the pin that a measurement meets is fixed here, as a patch of
Zephyr's own source, and not beside the tree.

- **Form.** A `git format-patch` mail per fix, `NNNN-<subject>.patch`, numbered from 0001 without a
  gap. Its message says what was wrong and why the change is right, in Zephyr's own words for a
  Zephyr commit, and ends with two trailers:
  `Applies-to: <the pin it was written against>` and `Upstream: <the upstream commit it copies, or
  that upstream's main does not have it, as of which of its commits>`.
  `scripts/lib/zephyr_patch_queue.py --check` holds both to the pin.
- **The tree it makes.** The provisioned workspace stays the pin: every lane and measurement on a host
  shares it, so nothing commits on it. The pin with the queue is a tree of its own,
  `zephyr_patch_queue.py --materialize`, built beside the workspace from a `git clone --shared` of it
  (which only reads it) and named by the queue's digest; its commits carry a fixed committer and the
  pin's date, so the same queue is the same commits on every host. Zephyr's build finds its west
  workspace from the tree, so the tree sits in a workspace of its own: the shared one's
  `.west/config` and a link to each of its other projects. A checkout in no workspace is refused.
  The entry's name ends in its layout (`w1`): a change of what an entry holds is a new layout, an
  entry of an earlier one is simply not read, and `zephyr_patch_queue.py --prune HOME` removes those;
  an entry of this layout that is not what its name says is damaged, and refused.
- **One module set.** `scripts/mcu-speed.sh` names the shared workspace's modules to CMake in both
  trees and refuses an image built with any other; the run records the set and its digest
  (`zephyr_modules`), so a run on each tree is compared on the tree alone.
- **Who chooses.** A command that builds Zephyr names its tree: `scripts/mcu-speed.sh --zephyr-queue
  none|apply`, which records the choice and the digest in its run (`zephyr`). Unnamed, a run of the
  matrix builds on `apply` and a build of its images alone (`--images-only`) on `none`.
- **A move of the pin.** Every patch's `Applies-to` is checked against the pin, so a new pin is
  refused until each patch is written again on it, or dropped because the pin carries the fix (its
  `Upstream` trailer says where to look).
- **Upstream.** A fix that upstream does not have is offered to it by the owner; the reports to send
  are drafted in docs/zephyr-upstream-drafts.md.

| patch | what it fixes | found by |
|---|---|---|
| 0001 | the card's driver lost every frame of 1,513 or 1,514 bytes: it asked for a packet the size of the frame and its FCS rounded up to a DWORD, which the allocator caps at the MTU and the Ethernet header | the MCU speed matrix's fragmenting cells (docs/mcu-speed-matrix.md, section 8) |
| 0002 | the driver dropped a frame it could not take with a fast-forward of the card's FIFO, which the datasheet allows only over four or more DWORDs and QEMU's model of the card gets wrong, so a guest that once ran out of receive packets read every later frame from the wrong word | the same matrix's receiving cells |
| 0003 | the network stack delivered a datagram it reassembled from IP fragments after the packets the interface received behind its last fragment, so a short datagram sent right after a long one arrived first | the matrix's fragmenting cells with 0001 and 0002 applied |
| 0004 | a datagram send asked not to wait held its thread for up to a second while the stack's TX packets were all taken: the packet was allocated with a wait of the stack's own, whatever the caller's | reading the stack for the bound of `wz-runtime-zephyr`'s datagram send |
