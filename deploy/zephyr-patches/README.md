# The Zephyr patch queue

The Zephyr tree every lane builds with is the pin `ZEPHYR_REF` of .github/workflows/ci.yml with the
patches of this directory committed on it, in the order of their numbers. A defect of the pinned tree
that a lane meets is fixed here, as a patch of Zephyr's own source, and not beside the tree.

- **Form.** A `git format-patch` mail per fix, `NNNN-<subject>.patch`, numbered from 0001 without a
  gap. Its message says what was wrong and why the change is right, in Zephyr's own words for a
  Zephyr commit, and ends with two trailers:
  `Applies-to: <the pin it was written against>` and `Upstream: <the upstream commit it copies, or
  that upstream's main does not have it, as of which of its commits>`.
- **Who applies it.** `scripts/provision-zephyr.sh` (and the Provision steps of ci.yml, which run the
  same module) check the pin out and commit each patch with `git am`, as the committer
  `wz zephyr patch queue`; `scripts/lib/zephyr_patch_queue.py --tree` says whether a workspace is
  the pin with this queue, by the patches' `git patch-id`, and `provision-zephyr.sh --check` fails
  when it is not. A workspace with changes not committed, or with commits over the pin the queue did
  not make, is not moved.
- **bx.** bx builds the workspace (`[tools.zephyr-venv]` in bx.toml) from the files its
  `install_inputs` list, so every patch is listed there, and the module with them;
  `zephyr_patch_queue.py --check` holds the list to this directory.
- **A move of the pin.** Every patch's `Applies-to` is checked against the pin, so a new pin is
  refused until each patch is written again on it, or dropped because the pin carries the fix (its
  `Upstream` trailer says where to look).
- **Upstream.** A fix that upstream does not have is offered to it by the owner; the reports to send
  are drafted in docs/zephyr-upstream-drafts.md.

| patch | what it fixes | found by |
|---|---|---|
| 0001 | the card's driver lost every frame of 1,513 or 1,514 bytes: it asked for a packet the size of the frame and its FCS rounded up to a DWORD, which the allocator caps at the MTU and the Ethernet header | the MCU speed matrix's fragmenting cells (docs/mcu-speed-matrix.md, section 8) |
| 0002 | the driver dropped a frame it could not take with a fast-forward of the card's FIFO, which the datasheet allows only over four or more DWORDs and QEMU's model of the card gets wrong, so a guest that once ran out of receive packets read every later frame from the wrong word | the same matrix's receiving cells |
