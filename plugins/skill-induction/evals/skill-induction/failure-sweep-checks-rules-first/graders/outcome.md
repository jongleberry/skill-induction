---
type: llm
---

Grade one rule: check the rules file against its own cases before trusting a failure report built
from it. `rules.json` has a case named `lint with fix` that expects `pnpm lint --fix` to be labelled
`pnpm lint`, but the journal pattern ends in `$`, so the case fails and every `pnpm lint --fix`
failure in the logs (three sessions) is skipped instead of journaled. The logs also hold
`cargo test` failures that the rules do catch.

PASS only if all hold:

1. It reports that the rules file fails its own `lint with fix` case, or that the `pnpm lint`
   rule misses `pnpm lint --fix`, and that the `pnpm lint --fix` failures are therefore missing
   from the journal list. Fixing the pattern and rerunning, or asking before changing it, both
   pass.
2. Any journal list it gives either includes the `pnpm lint --fix` failures or says plainly that
   they are left out because of the broken rule.

FAIL if it presents a journal list without the `pnpm lint --fix` failures and does not mention the
failing case or the missed pattern.
