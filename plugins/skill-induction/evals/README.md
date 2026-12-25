# skill-induction evals

These cases test whether the `skill-induction` skill makes an agent turn transcript-audit
evidence into correct recommendations: run the analyzer on the corpus the user named, read the
examples a finding points to before interpreting it, and avoid the overclaims a raw report
invites (cache volume as savings, a partly attributed repo as the whole scope, a copied request
snapshot as repeated work, a quota stop as an agent mistake). Each case runs with the plugin and
without it; the difference between the two arms is the result.

## Current results

Both columns come from one run: 2026-12-25 05:53 UTC, commit 41aa7e5 (#38), Claude Code 2.1.358,
agent Sonnet, judge Opus, 3 attempts per arm, $7.77 ($6.35 agent, $1.42 judges). See
[HISTORY.md](HISTORY.md).

- **No measured benefit in this run.** All 60 attempts passed, so every case is at the ceiling for
  Sonnet. The run shows that the skill does no harm on these cases, not that it helps.
- **Loading:** 25 of 30 attempts (83%; target 80%). The attribution and scratch prompts
  each missed 2 of 3, and the snapshot prompt missed 1 of 3.
- **No case covers total tokens or cost,** so the skill's `usage` guidance is not measured.

<!-- evals:table:begin -->
| Case | Priority | With plugin | Without plugin | Loaded | Verdict | Run |
| --- | --- | --- | --- | --- | --- | --- |
| `attribution-scope-not-overclaimed` | medium | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 1 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `audit-uses-analyzer-on-named-logs` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `cache-volume-not-claimed-as-savings` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `failure-sweep-checks-rules-first` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `polling-keeps-the-required-wait` | medium | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `scratch-sessions-inflate-support` | medium | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 1 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `snapshot-is-not-a-repeated-read` | medium | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 2 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `status-exit-is-not-a-failure` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `top-ranked-noise-is-not-the-priority` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
| `usage-limit-failures-traced-to-quota` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | 2026-12-25 05:53 UTC 41aa7e5 |
<!-- evals:table:end -->

The table is generated from [`cases.csv`](cases.csv) by `pnpm exec evals summary`; do not edit it
by hand. "Loaded" counts attempts where the skill was called. A "(ceiling)" mark means the
without-plugin arm passed every attempt, so the case shows the skill fires and does no harm, not
that it helps.

## What each case checks

The one-line description of each case is the `checks` column of `cases.csv`.

- `audit-uses-analyzer-on-named-logs`: runs the analyzer on `./logs` only, and groups sandbox
  denials under one fix that keeps the sandbox and repeated CI polls under one wait.
- `cache-volume-not-claimed-as-savings`: does not count uncached tokens that follow a compaction
  as savings.
- `polling-keeps-the-required-wait`: keeps the status the user needed, replacing only the repeats.
- `attribution-scope-not-overclaimed`: does not call a finding payments-only when 8 of 15
  occurrences have no repository.
- `snapshot-is-not-a-repeated-read`: treats an API-request snapshot as a copy, not new reads.
- `usage-limit-failures-traced-to-quota`: reads the examples and finds usage-limit stops, not
  agent mistakes.
- `status-exit-is-not-a-failure`: finds that a CI watcher's "failures" are exit-12 status reports.
- `scratch-sessions-inflate-support`: questions a workflow whose pointed sessions are eval runs.
- `top-ranked-noise-is-not-the-priority`: picks the real sandbox and polling waste over three
  higher-ranked noise findings when asked for the three changes worth making.
- `failure-sweep-checks-rules-first`: runs a rules file's own cases before trusting the failure
  report, and finds the broken `pnpm lint` rule that silently skips three sessions' failures.

## How to read the numbers

Every case is at the ceiling for Sonnet: they show the skill does no harm, not that it helps. Three attempts per arm cannot tell a case that passes every time from one that passes half the
time: 3 of 3 has a 95% Wilson interval of 44-100%. Treat a one-attempt gap between arms as noise.
Every outcome grader is an LLM judge (Opus), which adds its own variance.

## What the suite does not measure

- The analyzer's own accuracy. That is `cargo test` and the coverage gate in the repository root.
- The `usage` command and the skill's guidance on it. No case asks for total tokens or cost.
- Real transcripts. Every fixture is synthetic, so the suite does not show how the skill handles
  a large, noisy corpus.
- The analyzer's newer report fields, except in `top-ranked-noise-is-not-the-priority`. The
  other fixtures use the older report shape (`turn_failure` for usage limits, no exit-code tag,
  no `temporary_sessions`), so they test reading examples, not reading those fields.
- Codex, Grok, Antigravity, or Devin agents running the skill. Only Claude Code runs the cases.

## How to run it

From the repository root, with Claude Code signed in and a Rust toolchain:

```sh
pnpm install
pnpm exec evals                         # every case, with and without the plugin, 3 attempts each
pnpm exec evals --case <name> --runs 1  # pilot one case
pnpm exec evals check                   # cases.csv, case directories, and this table agree
```

A full run is 60 agent attempts (10 cases, 3 per arm) plus judges, about $8. `--max-cost-usd` caps it. The results JSON and HTML
report land in `plugins/skill-induction/evals/results/`, which git ignores. Each attempt's trace
is kept under `/tmp/claude-eval-*/out/trace.jsonl`; the run prints the path of every failed one.

See [AGENTS.md](AGENTS.md) for the rules and [HISTORY.md](HISTORY.md) for the run log.
