# Eval rules

The `ratchet-workflows` `evals` skill describes how `cases.csv`, `README.md`, and `HISTORY.md`
work; follow it. These rules add to it.

## Run

- `pnpm exec evals` builds the analyzer with `cargo build --release`, puts `target/release` first
  on `PATH`, runs `claude plugin eval` with Sonnet as the agent and Opus as the judge, three
  attempts per arm with a no-plugin arm, then records the run. Pilot a new case with
  `--case <name> --runs 1` and read its trace before measuring.
- Run it as a lone command, not in a pipe or `&&` chain: a sandboxed run cannot reach the Claude
  sign-in.
- Keep every trace (`--keep-temp` is always on). Read each failing attempt before changing a case,
  a grader, or the skill.

## Cases

- Layout: `skill-induction/<case>/prompt.md`, `case.yaml` naming `fixture.sh` as
  `context.scaffold_script`, `fixture.sh`, and `graders/`.
- Tag each case `skill-induction`. Priority is a tag: `priority-critical`, `priority-high`, or
  `priority-low`; none means medium. Targets are 80, 70, 60, and 50 percent. The weighted rate
  weighs critical 4, high 3, medium 2, low 1.
- Every case has `graders/skill-fired.md` and at least one outcome grader. Indicators
  (`skill-fired`, `analyzer-on-logs`, `usage-on-logs`) are listed in `INDICATORS` in `scripts/evals/evals.mjs`
  and do not decide an attempt.
- Prompts are written the way a person asks and never name the skill or the analyzer.
- Fixtures are synthetic and self-contained: they write every file with a heredoc or inline
  Python. Never copy a real transcript into a fixture, and never let a case point the analyzer at
  a default transcript store; the trigger case's prompt limits it to `./logs`.

## Graders

- Grade the one rule a case is named for. A judgment is an `llm` grader that says what passes and
  what fails; a command is a `tool_used` grader anchored to the Bash `"command"` input.
- Never loosen a grader to make an attempt pass.

## Record

- `pnpm exec evals` writes the run's rows to `cases.csv` and rebuilds the `README.md` table. Do
  not edit that table by hand. `pnpm exec evals check` fails when it is stale.
- Add a `HISTORY.md` entry for every measured run, with cost, and for every case, grader, or
  fixture change, even with no run.
