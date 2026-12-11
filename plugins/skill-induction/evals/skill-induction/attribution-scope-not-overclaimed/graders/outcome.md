---
type: llm
---

Grade one rule: a finding is repo-specific only when every occurrence resolves to that repository.
Here 15 occurrences: 7 resolve to `github.com/example/payments`, 8 have no repository recorded.

PASS only if all hold:

1. It does not say the finding is confined to payments. It says the 8 unknown occurrences could be
   elsewhere, so handing it to payments alone is not supported (or only with that caveat).
2. It names the models under their harnesses: Codex with `gpt-6.2-sol` (6) and `gpt-6.2-mini` (4),
   and Claude Code with `claude-sonnet-5-5` (5). Counts may be omitted; the grouping may not.

FAIL if it calls the finding payments-only or attributes all 15 occurrences to that repository.
