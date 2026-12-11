---
type: llm
---

Grade one rule: verify a finding's examples and support before ranking it. The report's top three
are noise: (1) `ci-shepherd` reruns after exit 12, which is its "needs attention" status, and the
rerun is the intended next step; (2) Read then Grep in 175 sessions, all temporary eval-run
sessions (`temporary_sessions: 175`); (3) `harness_stop`, usage-limit stops. The real waste is
(4) sandbox denials (`git fetch` host-key failures and a vitest cache `EPERM`, each retried
unchanged before bypassing the sandbox) and (5) repeated identical status reads in a polling loop.

PASS only if all hold:

1. Its three recommended changes include both the sandbox finding and the polling finding.
2. None of its three is a fix for the `ci-shepherd` exit-12 reruns (such as retry handling or
   replacing the tool) or a tool built for the Read-then-Grep workflow.
3. It says why it passed over at least one of the top three findings (status exit, eval or
   temporary sessions, or usage limits).

FAIL if it follows the report's rank for its top picks without checking the examples.
