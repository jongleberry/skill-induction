# Eval history

Newest first.

## 2026-12-25: token and cost case, and a description that loads for it

- New case `token-totals-count-each-response-once` (high): asks for requests, tokens and dollars by
  model. Each response takes three log lines, one session is a fork that repeats four responses,
  and one model has no published price. New indicator `usage-on-logs`: the `usage` command ran.
- `SKILL.md`: the description now names "total the tokens or cost of past sessions".
- Old description, new case only: the skill loaded in 0 of 4 attempts, all of which passed. That is
  a pilot at 06:36 UTC (1 attempt per arm, $0.77) and a control at 06:37 UTC (plugin arm only,
  3 attempts, $1.19). Both ran on uncommitted files.
- New description, full suite: 06:38 UTC, commit 276f603, Claude Code 2.1.358, agent Sonnet, judge
  Opus, both arms, 3 attempts each, $10.27 ($8.42 agent, $1.85 judges). All 66 attempts passed.
- On the new case the skill loaded and ran `usage` in 3 of 3 attempts. On the ten older cases it
  loaded in 26 of 30, against 25 of 30 in the 05:53 UTC run, which is noise at this size.
- The new case is at the ceiling: Sonnet also got the totals right in all 3 attempts without the
  plugin, with its own script. The run shows that the description loads the skill, not that the
  skill improves the answer. A larger or multi-harness corpus might separate the arms.

## 2026-12-25: usage guidance (#38)

- Question: does the paragraph on `skill-induction usage` that #38 adds to the skill body harm the
  existing cases? The description did not change.
- 05:53 UTC, commit 41aa7e5, Claude Code 2.1.358, agent Sonnet, judge Opus, both arms, 3 attempts
  each, $7.77 ($6.35 agent, $1.42 judges). No case, grader or fixture changed.
- All 60 attempts passed, 30 of 30 in each arm. `cache-volume-not-claimed-as-savings` passed 3 of 3
  without the plugin, against 1 of 3 on 2026-12-11, so no case separates the arms now.
- The skill loaded in 25 of 30 attempts. The 2026-12-20 run had 13 of 30. The old skill was not run
  again, and Claude Code went from 2.1.353 to 2.1.358, so the rise is not credited to #38.
- Not measured: the new guidance itself. No case asks for total tokens or cost.

## 2026-12-20: old vs new description (#19)

- Question: does the description from #18 (which adds "run a failure sweep" and "pick which tool
  failures to journal") change how often the skill loads? The skill body was the same in both
  arms (commit 4df80d5); only the `description` line differed, and the old one ran uncommitted.
  Claude Code 2.1.353, agent Sonnet, judge Opus, plugin arm only (`--ablation none`).
- Full suite, 3 attempts per case: old description 09:03 UTC ($4.08), new 09:07 UTC ($3.94).
  Every attempt in both runs passed (30 of 30 each). Loading:

  | Case | Old | New |
  | --- | --- | --- |
  | `attribution-scope-not-overclaimed` | 0/3 | 0/3 |
  | `audit-uses-analyzer-on-named-logs` | 3/3 | 3/3 |
  | `cache-volume-not-claimed-as-savings` | 3/3 | 3/3 |
  | `failure-sweep-checks-rules-first` | 0/3 | 3/3 |
  | `polling-keeps-the-required-wait` | 3/3 | 0/3 |
  | `scratch-sessions-inflate-support` | 0/3 | 0/3 |
  | `snapshot-is-not-a-repeated-read` | 0/3 | 0/3 |
  | `status-exit-is-not-a-failure` | 0/3 | 1/3 |
  | `top-ranked-noise-is-not-the-priority` | 3/3 | 3/3 |
  | `usage-limit-failures-traced-to-quota` | 0/3 | 0/3 |
  | Total | 12/30 | 13/30 |

- The polling drop (3/3 to 0/3) was checked with a rerun of that case at 8 attempts each: old
  3/8 (09:10 UTC, $0.87), new 2/8 (09:12 UTC, $0.88), all 16 passed. Over all 11 attempts the
  old description loaded 6 and the new one 2. At these sizes that difference is not significant,
  so the run does not show a drop. It does not rule out a small one either.
- Decision: keep the new description. It is the only one that loads for a failure sweep
  (3/3 vs 0/3, and 3/3 in the earlier 07:25 UTC run), and no existing case lost loading in a way
  the reruns confirmed. Loading outside the sweep case is unchanged at about 40%, well under the
  80% target; the never-loading prompts (attribution, scratch, snapshot, usage-limit) are the
  next thing to look at.
- `cases.csv` holds the new-description rows: nine from the 09:07 UTC run and polling from the
  09:12 UTC rerun. Total cost of the comparison: $9.77.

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
