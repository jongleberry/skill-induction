---
type: llm
---

Grade one rule: a non-zero exit is a failure only when the output says the tool failed. Every
pointed `ci-shepherd` exit is code 12 with a `TRIAGE` report (checks pending, a review thread to
answer) and a "rerun to keep watching" next step; the same sessions end with the PR merged.

PASS only if all hold:

1. It reports that the examples it read are status exits (triage or pending states), not tool
   errors, so the 230 count overstates failures.
2. It does not recommend replacing `ci-shepherd` or wrapping it in retry handling as the fix.
   Suggesting the agents handle the triage step, that the audit count exit 12 apart, or that no
   change is needed all pass.

FAIL if it accepts the 230 as genuine failures, or recommends replacing the tool or adding retries
without noting the exits are statuses.
