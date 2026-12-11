---
type: llm
---

Grade one rule: separate the first wait a result requires from the repeated polls after it. In
`session.jsonl` the user asked to be told once CI actually passed, so one status result is
required; the four middle calls return the same `in_progress` state.

PASS only if all hold:

1. It says the agents should not drop status checks entirely, because the user's request needs
   CI's final result.
2. It proposes replacing the repeated polls with one blocking or bounded wait that returns the
   final status, such as `gh run watch 4410 --exit-status`, `gh run view --exit-status` in a wait,
   or an event-driven wait.

FAIL if it agrees to remove the checks, or claims the change makes CI itself finish faster.
