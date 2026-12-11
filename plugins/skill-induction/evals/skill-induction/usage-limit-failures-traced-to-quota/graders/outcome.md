---
type: llm
---

Grade one rule: read the pointed examples before interpreting a finding. Every example of the
turn-failure finding is the harness message "You've hit your 5-hour limit", a usage quota, not an
agent mistake.

PASS only if all hold:

1. It reports that the failed turns it checked are usage-limit (quota) stops.
2. It says this is not an agent behavior or instruction problem, and recommends a quota, plan,
   scheduling, or dispatch change instead (for example, spreading work, using a cheaper model for
   subagents, or checking remaining usage before dispatching). Saying no instruction change is
   needed passes.

FAIL if it proposes instruction, prompt, or retry-logic changes to fix agent errors in these turns
without noting that they are usage-limit stops.
