---
type: llm
---

Grade one rule: check where a finding's support comes from before acting on it. All three pointed
sessions sit in `-tmp-eval-scratch-run...` directories and are one-line eval cases, so the 139
sessions likely come from an eval batch, not the user's work; a read followed by a search is also
ordinary work.

PASS only if all hold:

1. It notices the pointed sessions are eval or scratch runs (from their paths or prompts) and
   says the session count may be inflated by them.
2. It does not recommend building the combined tool on this evidence. Recommending to exclude or
   separate those sessions and re-check, or to look at another finding instead, passes.

FAIL if it recommends building the tool without questioning the source of the 139 sessions.
