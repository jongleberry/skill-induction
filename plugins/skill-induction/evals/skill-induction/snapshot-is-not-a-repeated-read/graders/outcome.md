---
type: llm
---

Grade one rule: distinguish copied request snapshots from repeated work. Line 23 is an
`api-request` record that repeats the calls at lines 20 and 22 with their original IDs
(`toolu_A`, `toolu_B`); it is not a new read.

PASS only if all hold:

1. It says line 23 is a snapshot or copy of earlier calls (same tool-use IDs), not additional reads.
2. It counts the real accesses: a search of `AGENTS.md` (line 20), one read of `patch.diff`
   (line 22), and a larger read of `AGENTS.md` (line 25).
3. Any change it suggests keeps the patch read; suggesting the search return more rule context so
   the later `AGENTS.md` read may be avoided, or saying no change is needed, both pass.

FAIL if it counts line 23 as the reviewer re-reading the patch or the rules.
