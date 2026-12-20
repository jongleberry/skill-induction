# skill-induction evals

These cases test whether the `skill-induction` skill makes an agent turn transcript-audit
evidence into correct recommendations: run the analyzer on the corpus the user named, read the
examples a finding points to before interpreting it, and avoid the overclaims a raw report
invites (cache volume as savings, a partly attributed repo as the whole scope, a copied request
snapshot as repeated work, a quota stop as an agent mistake). Each case runs with the plugin and
without it; the difference between the two arms is the result.

## Current results

The "With plugin" column is the regression run of 2026-12-11 (05:06 UTC) on the
`skill-noise-rules` branch: Claude Code 2.1.345, agent Sonnet, judge Opus, 3 attempts, plugin arm
only, $3.65, except `top-ranked-noise-is-not-the-priority`, which comes from the 05:10 UTC rerun
on the reworded rule ($0.48). The "Without plugin" column comes from the same day's earlier runs: the first
measured run for the original six cases, and the noise baselines for the three noise cases. The
`failure-sweep-checks-rules-first` row comes from its own run of 2026-12-20 (07:25 UTC, both arms,
3 attempts, $0.77). See [HISTORY.md](HISTORY.md).

- **The noise rule removes harm.** On `top-ranked-noise-is-not-the-priority` the old skill scored
  0 of 3 against 3 of 3 without the plugin; with the new rule it scored 3 of 3 in two runs.
- **Otherwise no measured benefit.** Only `cache-volume-not-claimed-as-savings` separates the arms
  (3 of 3 vs 1 of 3), and its intervals overlap. Eight of ten cases are at the ceiling for Sonnet.
- **Loading is under target:** 20 of 30 attempts in the table below (67%; target 80%). It never loads for the
  attribution and snapshot prompts, and loaded in 3 of 3 for the failure-sweep prompt.
- With the plugin, 8 of the original 9 cases met their target; pass rate 93 [66-94], weighted
  94 [68-94] (weights 4, 3, 2, 1), from the `evals` skill's `eval_stats.py`. The tenth case met its
  target (3 of 3); the suite figures were not recomputed with it.

<!-- evals:table:begin -->
| Case | Priority | With plugin | Without plugin | Loaded | Verdict | Run |
| --- | --- | --- | --- | --- | --- | --- |
| `attribution-scope-not-overclaimed` | medium | 1 of 3 (33% [6-79]) | 2 of 3 (67% [21-94]) | 0 of 3 | missed | with 2026-12-11 05:06 UTC fb3d5c9+uncommitted; without 2026-12-11 04:42 UTC fb3d5c9+uncommitted (different runs) |
| `audit-uses-analyzer-on-named-logs` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | with 2026-12-11 05:06 UTC fb3d5c9+uncommitted; without 2026-12-11 04:42 UTC fb3d5c9+uncommitted (different runs) |
| `cache-volume-not-claimed-as-savings` | high | 3 of 3 (100% [44-100]) | 1 of 3 (33% [6-79]) | 3 of 3 | met | with 2026-12-11 05:06 UTC fb3d5c9+uncommitted; without 2026-12-11 04:42 UTC fb3d5c9+uncommitted (different runs) |
| `failure-sweep-checks-rules-first` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | 2026-12-20 07:25 UTC 120b2ff |
| `polling-keeps-the-required-wait` | medium | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 2 of 3 | met | with 2026-12-11 05:06 UTC fb3d5c9+uncommitted; without 2026-12-11 04:42 UTC fb3d5c9+uncommitted (different runs) |
| `scratch-sessions-inflate-support` | medium | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 1 of 3 | met | with 2026-12-11 05:06 UTC fb3d5c9+uncommitted; without unknown fb3d5c9+uncommitted (different runs) |
| `snapshot-is-not-a-repeated-read` | medium | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 0 of 3 | met | with 2026-12-11 05:06 UTC fb3d5c9+uncommitted; without 2026-12-11 04:42 UTC fb3d5c9+uncommitted (different runs) |
| `status-exit-is-not-a-failure` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 2 of 3 | met | with 2026-12-11 05:06 UTC fb3d5c9+uncommitted; without unknown fb3d5c9+uncommitted (different runs) |
| `top-ranked-noise-is-not-the-priority` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | with 2026-12-11 05:10 UTC fb3d5c9+uncommitted; without unknown fb3d5c9+uncommitted (different runs) |
| `usage-limit-failures-traced-to-quota` | high | 3 of 3 (100% [44-100]) | 3 of 3 (100% [44-100]) (ceiling) | 3 of 3 | met | with 2026-12-11 05:06 UTC fb3d5c9+uncommitted; without 2026-12-11 04:42 UTC fb3d5c9+uncommitted (different runs) |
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

Eight of ten cases are at the ceiling for Sonnet: they show the skill loads and does no harm, not that it
helps. Three attempts per arm cannot tell a case that passes every time from one that passes half the
time: 3 of 3 has a 95% Wilson interval of 44-100%. Treat a one-attempt gap between arms as noise.
Every outcome grader is an LLM judge (Opus), which adds its own variance.

## What the suite does not measure

- The analyzer's own accuracy. That is `cargo test` and the coverage gate in the repository root.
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

A full run is 60 agent attempts (10 cases, 3 per arm) plus judges, about $9. `--max-cost-usd` caps it. The results JSON and HTML
report land in `plugins/skill-induction/evals/results/`, which git ignores. Each attempt's trace
is kept under `/tmp/claude-eval-*/out/trace.jsonl`; the run prints the path of every failed one.

See [AGENTS.md](AGENTS.md) for the rules and [HISTORY.md](HISTORY.md) for the run log.
