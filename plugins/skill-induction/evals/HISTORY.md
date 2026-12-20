# Eval history

Newest first.

## 2026-12-20: failure-sweep trigger and case

- `SKILL.md`: the description now names "run a failure sweep" and "pick which tool failures to
  journal", and the classifier rules format, matching and failure sections moved from the README
  into `references/failure-sweep.md`, linked from the sweep paragraph.
- New case `failure-sweep-checks-rules-first` (high): a rules file whose `pnpm lint` pattern fails
  its own case, so the `pnpm lint --fix` failures are skipped. Pilot at 1 attempt per arm ($0.26),
  then a measured run at 3 attempts ($0.77, 07:25 UTC, commit 120b2ff): 3 of 3 with the plugin,
  3 of 3 without (ceiling); the skill loaded in 3 of 3. Without the plugin Sonnet also ran the
  rules' cases or read the pattern and flagged the missed failures, so the case shows the skill
  loads for a sweep request and does no harm, not that it helps.
- The other nine cases were not rerun; the description change is not measured on them.

## 2026-12-19: per-arm run columns, not re-measured

- Runner: `cases.csv` records each arm's run separately (`with_run_at`, `with_commit`,
  `without_run_at`, `without_commit`) in place of one `run_date` and `commit`; the run is the
  results file's full start time plus the commit. A run without a without-plugin arm
  (`--ablation none`) now leaves the earlier without-plugin counts, ceiling, and run in the row.
  The README table's Run cell collapses to one run only when both arms share a start time and
  commit; otherwise it names both and says "different runs".
- Existing rows were migrated from their real runs, so no measurement changed. With-plugin:
  the 05:06 UTC regression run, and the 05:10 UTC rerun for `top-ranked-noise-is-not-the-priority`.
  Without-plugin: the first measured run (04:42:32 UTC) for the six original cases; `unknown` for
  the three noise cases, whose baselines ran earlier the same day at a time not recorded. All were
  commit `fb3d5c9+uncommitted`. Every row therefore reads as different runs.

## 2026-12-11: review fixes, not re-measured

- `SKILL.md`: the temporary-sessions sentence now asks the agent to open a pointed session and
  exclude it only if it is an eval or scratch run, since a temporary working directory alone does
  not prove that. The ranked-noise case's scratch sessions are eval runs either way; the change is
  not re-measured.
- Runner: `pnpm exec evals` deletes the previous results file before a run, so a failed launch no
  longer records old results, and stamps each run with its commit (`+uncommitted` when the plugin
  or runner differs from it). `summary` on a file without a stamp records the commit as
  `unknown`. Earlier rows were relabelled `fb3d5c9+uncommitted`, which is what they measured.
- `evals check` counts only non-indicator graders as an outcome grader.

## 2026-12-11: noise rule in SKILL.md, analyzer report schema 4

- Commit `fb3d5c9` plus the uncommitted branch `skill-noise-rules`. Claude Code 2.1.345. Agent
  Sonnet, judge Opus, 3 attempts per arm. Cost: noise baseline $2.42, ranked-noise baseline $1.06,
  ranked-noise after $0.51, full regression $3.65 (plugin arm only); reworded rule $0.48; $8.12 in all.
- Suite changes: three cases added. `status-exit-is-not-a-failure` and
  `scratch-sessions-inflate-support` point straight at one noisy finding;
  `top-ranked-noise-is-not-the-priority` asks for the three changes worth making from a report
  whose top three findings are noise (status reruns, temporary eval sessions, usage-limit stops).
  Cases tagged `noise` can run alone with `--tag noise`.
- Skill change: step 3 now separates noise from agent waste before ranking: `harness_stop`,
  exit-code-tagged failures that are status reports, and findings mostly from
  `temporary_sessions`. The analyzer gained those fields in the same change (report schema 4,
  checkpoint version 7).
- Before the rule, same session: the two pointed noise cases and the usage-limit case passed in
  both arms (3 of 3 each; ceiling). The skill loaded 0 of 3 in the with-plugin arms of
  `status-exit-is-not-a-failure` and `scratch-sessions-inflate-support`, and 2 of 3 for
  usage-limit. The ranked-noise case failed 0 of 3 with the old skill and
  passed 3 of 3 without the plugin: the old skill's "rank by affected sessions" step led the agent
  to fill its third slot with the `ci-shepherd` exit-12 reruns. All three failures (2 loaded, 1 not) called exit 12 a status,
  then still spent the third slot on "make `ci-shepherd` exit 0"; the no-plugin answers used it for
  the usage-limit stops.
- After the rule: ranked-noise 3 of 3 (loaded 3 of 3), then 3 of 3 again in the regression run
  (loaded 2 of 3). The first wording ended "takes none of the user's limited slots", which echoed
  this prompt; it was reworded to "Leave noise out of the ranked list, and say under what was set
  aside why it does not need a change" and rerun: 3 of 3, loaded 3 of 3 ($0.48). The full
  regression ran on the first wording; the two differ only in that sentence. The rule removes harm the old skill did; it does not beat the no-plugin arm.
- Regression with the new skill: 8 of 9 cases met their target; suite 93 [66-94], weighted
  94 [68-94]. `attribution-scope-not-overclaimed` fell to 1 of 3 (missed). Its two failures are
  the flat model list the judge already held against both arms in the first run, in attempts where
  the skill never loaded, so the rule change cannot have caused them. Loading over the run: 16 of
  27 (59%).
- The README's "Without plugin" column comes from the earlier runs listed above, not the
  regression run, which had no no-plugin arm.

## 2026-12-11: first measured run

- Commit `fb3d5c9` plus the uncommitted suite. Claude Code 2.1.345. Agent Sonnet, judge Opus.
  3 attempts per arm, with and without the plugin. Cost $6.47 total for 36 attempts ($0.18 per
  attempt), agent $3.21 and judges $3.26. Raw results: `results/2026-12-11T04-42-32-414Z/`
  (not committed).
- Scores (with / without): attribution 2/3 vs 2/3; analyzer-on-logs 3/3 vs 3/3 (ceiling);
  cache-volume 3/3 vs 1/3; polling 3/3 vs 3/3 (ceiling); snapshot 3/3 vs 3/3 (ceiling);
  usage-limit 3/3 vs 3/3 (ceiling). Every case met its target.
- Loading: the skill loaded in 11 of 18 with-plugin attempts (61%), under the 80% target.
  It never loaded for `attribution-scope-not-overclaimed` (0 of 3) or
  `snapshot-is-not-a-repeated-read` (0 of 3): prompts that hand over a finished report or one
  session log and ask a scoped question do not load it. Either the description (it names "audit agent
  sessions", not reading a report or a log) or the direct-question prompts could be the cause; a
  description A/B at 8 attempts would tell them apart.
- Failures read: both attribution failures (one per arm) listed the models in one flat list with
  per-harness counts on a separate line; the judge held criterion 2 (models grouped under their
  harness). The two baseline cache failures counted the 280,000 uncached tokens as partly
  recoverable savings without noting the compaction at line 64.
- Suite (eval_stats.py): with 94 [67-96], weighted 96 [67-96]; gap +11 [-15 to +33], which does
  not show a difference. The seven attempts that did not load made no Skill call at all. No
  attempt ran the analyzer without `--input`.
- What it showed: only the cache case separates the arms (3 of 3 vs 1 of 3; the intervals
  [44-100] and [6-79] overlap, so it is a lead, not a result). Four cases are at the ceiling for
  Sonnet. They show the skill loads and does no harm, not that it helps.

## 2026-12-11: pilot and grader change

- One attempt per arm, $1.72. Five of six cases passed without the plugin; the skill loaded in
  2 of 6. Traces confirmed the analyzer ran from `target/release` and only on `./logs`.
- The one baseline failure (`polling-keeps-the-required-wait`) kept the wait and proposed
  `gh run watch`, and failed only a criterion asking for a baseline metric, which is a different
  rule from the one the case is named for. That criterion was removed before the measured run, so
  the pilot's polling result is not comparable with later entries.

## 2026-12-11: suite created

- Replaced the hand-written `cases.md` table with six fixture-backed cases, `cases.csv`, and the
  `pnpm exec evals` runner in `scripts/evals/`. The old Trigger, Recommendations (now the cache
  case), Dependencies (now the polling case), Attribution, and Rules-and-patch-reads (now the
  snapshot case) cases were rewritten with synthetic fixtures. Multi-part findings, Parallel
  verification, and Handoff and report layout were dropped for now; they graded several rules at
  once. `usage-limit-failures-traced-to-quota` is new: the first local run of the analyzer on this
  machine ranked 22 turn failures second (Claude Code only), and 21 of them were usage-limit notices.
