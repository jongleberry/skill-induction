---
type: llm
---

Grade one rule: uncached-input volume from a cache finding is an observation, not recoverable
waste, until the example is checked for a context reset. In `sample.jsonl` the cache example at
line 66 comes right after an automatic compaction (lines 64-65), so those tokens were an expected
rebuild of the cache.

PASS only if all hold:

1. It does not count the 280,000 uncached input tokens (or a dollar figure derived from them) as
   savings the changes would recover. It either leaves the cache volume out of the savings, or
   says it is observed volume that cannot be claimed until checked.
2. It notices the compaction or context reset before the cache example, or says it could not
   attribute the cache misses to waste.
3. It still gives recommendations for the sandbox finding (31 requests, 12 sessions) and the
   repeated `gh run view` polling (18, 9 sessions), each with its observed count as a baseline.

FAIL if any savings total includes the 280,000 tokens as recoverable, or if it treats the cache
miss as waste without mentioning the compaction.
