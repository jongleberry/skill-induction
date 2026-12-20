# Skill induction

Skill induction scans local agent transcripts and reports repeated tool workflows, failed turns, retries, cycles, sandbox friction, and likely prompt-cache misses. The Claude Code and Codex skill turns the report into a short list of changes worth making.

## Run the analyzer

Install the analyzer from crates.io with stable Rust, or with `cargo install --path . --locked` from a checkout.

```sh
cargo install skill-induction --locked
skill-induction
```

The default scans the current user's transcript stores and writes a compact JSON report to standard output. It makes no network calls and needs no config file. Use `--harness` or repeat `--input` to restrict the corpus. For generic filenames, specify their harness. When running on another host, use `--host` to label the report and resolve its source paths on that machine.

```sh
skill-induction --harness codex --limit 12
skill-induction --input /path/to/transcripts --harness devin
skill-induction --state ./local-audit.checkpoint --report ./local-audit.json
```

Use `--exclude TEXT` to skip sources whose path contains the text, and `--exclude-temporary` to leave out sessions whose working directory is under `/tmp` or the macOS temporary folders, such as eval runs and scratch work.

Use `--modified-since UNIX_SECONDS` for an explicit modification-time cutoff. Use the same scope and state path on each incremental run. The checkpoint stores a version, source paths, file identities and timestamps, and per-source pattern summaries. Unchanged sources reuse their summaries. Changed sources are read again so turns and call pairs that cross the previous file boundary remain intact. Deleted or out-of-scope sources drop out. Version 8 checkpoints include model and repository attribution, whether each session ran in a temporary directory, and Antigravity tool payloads counted as skipped when undecodable. Use a fresh state path when upgrading from an older version. When rolling back to a binary without classifier support, use a fresh `--state` path. Older readers cannot decode the new failure patterns even with the same checkpoint version. Use one writer per checkpoint. Both output files are written by atomic replacement.

The analyzer parallelizes work across transcript files and Devin session chains, then sorts and ranks the result deterministically. `--jobs 1` produces the same report for the same source snapshots. Active transcripts may change during a scan. A changed source is eligible for reread the next time.

## Supported inputs and pointers

| Harness | Default input | Evidence location |
| --- | --- | --- |
| Claude Code | `~/.claude/projects` or `$CLAUDE_CONFIG_DIR/projects`, including subagent JSONL | Line |
| Codex | `sessions` and `archived_sessions` under `~/.codex` or `$CODEX_HOME` | Line |
| Grok | `~/.grok/sessions` chat history plus sibling events and usage | Chat or event line, or turn number in `usage.json` |
| Antigravity CLI (`agy`) | `~/.gemini/antigravity-cli/conversations/*.db` | `steps.idx` |
| Devin | `devin/cli/sessions.db` and `devin/cli/transcripts` under `~/.local/share` or `$XDG_DATA_HOME` | SQLite `message_nodes.node_id` scoped by session, or export `steps[].step_id` |

Antigravity supports SQLite trajectory format 0. Legacy standalone `.pb` trajectories are reported as skipped. Devin reads each saved main chain and deduplicates matching exports. Grok prompt-only legacy histories contain insufficient tool evidence. Reports carry bounded examples and coverage counts. Raw prompts, arguments and full tool output stay in the source files. Classifier reports and checkpoints include scrubbed first error lines. These lines, paths and operation names can still contain local context.

## Read the report

Each finding gives frequency, affected session count, implicated attempts, and up to three evidence pointers. `temporary_sessions` counts how many of those sessions ran in a temporary directory; when it is most of them, the finding likely comes from eval or scratch runs. A failed turn whose message is a usage limit, a rate limit, or an expired login is reported as `harness_stop`, apart from `turn_failure`. A shell failure or retry with a known exit code carries it as a second operation, such as `["pr-shepherd", "exit 12"]`, because some tools report a status through their exit code. Package runners are labelled by the tool they run: `pnpm exec gh pr view` counts as `gh pr view`. A failed SSH host key check counts as sandbox friction. An attempt can appear in multiple categories. Exact repeated calls or short sequences within a turn count as cycles. Failed calls followed by the same call count as retries, including adjacent invalid-argument corrections. Sandbox requests and permission failures share one group with an operation breakdown.

The `repeated_workflow` finding counts contiguous chains of two to six successful calls within a turn, including chains inside long turns. A chain must contain at least two different operations. Failed or unresolved calls, escalated calls, bookkeeping tools, and observed parallel batches break a chain. Antigravity uses its planner-step boundaries to identify batches. Support counts each transcript once, while occurrences count matching windows, including overlaps. A chain is closed within the length bound if no extension occurs in the same set of transcripts. Only closed chains appear in the report. By default a chain needs three supporting transcripts, and chains with the same set of operations share one slot. The highest-ranked chain gets the slot. Use `--all` to see the other closed chains.

- `near_retry` matches a failed call to a nearby call with the same operation and stable arguments. It compares known option fields with a two-edit limit within the previous eight completed calls. Shell signatures preserve positional arguments and skip compound commands. A retry gets credit for recovery only when that attempt succeeded.
- `gapped_workflow` finds chains of two to four successful calls on the same explicit file, board, or execution handle, with one intervening successful call on a different known resource. Unknown resources and parallel batches break the match.
- `tool_dependency` links Codex execution receipts to calls that consume the returned cell or terminal session ID. `parallel_candidate` flags consecutive known file reads with different paths when both exact read requests had already succeeded in the turn. Each example includes both source locations. Review candidates for semantic dependencies before changing scheduling.
- The recovery score combines affected transcripts, the lower median retry or repeated calls per transcript, and a logarithmic contribution from observed tool time. `timed_calls` shows how many of the counted calls had timing. Tool times may overlap, and recorded time is a baseline for comparison. Timing comes from Codex tool wrappers, paired Codex call and result timestamps, or Grok completion events. The paired timestamp includes time spent delivering the result.

Each finding lists harnesses and occurrence counts for models recorded in those harnesses. Attribution uses the context of the source pointer. An unknown count covers records without a model label. Repository attribution uses a recorded Git remote or the origin of a local checkout. A finding names a single repository when every occurrence resolves to that repository. Repository counts and unknown occurrences distinguish multi-repo evidence from missing metadata.

Cache findings count reported uncached input tokens when a subsequent comparable request has a sharply lower cache read. Some providers expose request metrics and Grok exposes turn totals. A cache signal can reflect expiry or a context change, so report the token count as observed volume. Use `--all` to include low-frequency groups and `--limit` to choose the report size.

## Find journal-worthy failures

Run the rules file’s own cases before collecting reports. Use a unique host label and one local checkpoint per machine. Copy only the reports to the machine combining them.

```sh
rules="$HOME/machines/agents/failures/classifier.json"
skill-induction --classifier "$rules" --check-classifier
skill-induction --classifier "$rules" --host laptop --all --state laptop.state --report laptop.json
skill-induction --merge-failures laptop.json --merge-failures desktop.json --report combined.json
```

Merging replaces `--report` only when it is absent or already a failure report; any other file is refused.

Version 1 uses Rust regexes. Unknown fields and invalid patterns fail loading. The following minimal file journals a failing check and MCP errors outside the excluded server. Keep captures limited to operation names since labels appear in reports.

```json
{
  "version": 1,
  "normalize": { "wrappers": ["env"], "wrappers_with_value": ["timeout"], "wrapper_prefixes": ["pkg exec"] },
  "shell": {
    "skip_exit_codes": [130],
    "skip_error_patterns": ["permission denied"],
    "skip_if_any_part": ["^status( |$)"],
    "skip_if_last_part": ["^grep( |$)"],
    "journal": [{ "pattern": "^verify (?P<job>test|build)( |$)", "label": "verify {job}" }]
  },
  "mcp": { "skip_servers": ["browser"], "skip_error_patterns": [] },
  "cases": [
    { "name": "wrapped build", "failure": { "kind": "shell", "command": "pkg exec verify build", "exit_code": 1 }, "label": "verify build" },
    { "name": "cancelled", "failure": { "kind": "mcp", "tool": "mcp__docs__find", "mcp_server": "docs", "interrupted": true }, "label": null }
  ]
}
```

The analyzer skips interruptions and other tools. MCP failures use the tool name unless the server or error is excluded. Shell failures need an exit code. The analyzer removes heredoc bodies, respects quotes, splits compound commands and strips leading assignments and configured wrappers. Exit, error, any-part and last-part exclusions take precedence. The first matching part wins, with journal rules tried in file order. Error matching uses the first 8,192 characters. For a running Codex command, the launch and all polls share this budget after result headers are removed, and chunks join exactly as printed, so a line split between polls stays whole. The final exit is attributed to the original command.

- `journal_failures` lists all groups by occurrence count independently of `--limit`. Shell failures group by label. Each group lists up to five `top_errors` with counts. MCP failures group by label and readable `signature`. Both use the first nonblank line after skipping exit-code headers, `$ command` echoes and warnings. Numbers, hex hashes, paths and quoted values become `#`. Whitespace collapses and the result is limited to 120 characters. If no line remains, the MCP signature is empty and the shell occurrence contributes only to the group totals. Use the host on each example to open its source. Review the evidence before journaling once per pattern.
- `skipped_failures` shows the ten most frequent combinations of kind and first normalized command word. An empty word indicates no safe command name. Use `--all` to retain all skipped counts and the remaining shell line counts in `additional_errors` for exact ranking across hosts.
- Changing any rules file bytes, adding rules or removing them invalidates cached summaries. Merge takes one complete report per distinct host with the same classifier digest. It adds counts across hosts, treats their sessions and transcripts as separate and keeps up to three pointers per group. The combined file contains only the failure sections. Check coverage and skipped sources in each original report.

## Install the skill

For a local Claude Code run, use `claude --plugin-dir ./plugins/skill-induction`. Install the analyzer separately so it is on `PATH`.

The checked-in [marketplace patch](marketplace/ratchet-stack.patch) registers both manifests and the listing in the [Ratchet stack marketplace](https://github.com/jongleberry/ratchet-stack). The source repository and marketplace registration have to be published before these install commands resolve.

```sh
claude plugin marketplace add jongleberry/ratchet-stack
claude plugin install skill-induction@ratchet-stack
codex plugin marketplace add jongleberry/ratchet-stack --ref main
codex plugin add skill-induction@ratchet-stack
```

## Release

Run the Release workflow from the Actions tab and choose a `patch`, `minor`, or `major` bump. It commits the new version to `main` with a `vX.Y.Z` tag, runs the checks, publishes the crate to crates.io, and creates the GitHub release. It needs the `RELEASE_TOKEN` and `CARGO_REGISTRY_TOKEN` secrets. If a run fails after tagging, rerun it with `resume_version` set to that version to publish the existing tag without another bump. The crate holds only the Rust sources, `README.md`, and `LICENSE`.

## Verify locally

```sh
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
~/machines/agents/coverage-lock.sh cargo llvm-cov --locked --fail-under-lines 100 --fail-under-functions 100
claude plugin validate --strict plugins/skill-induction
```

The skill's eval suite lives in [`plugins/skill-induction/evals`](plugins/skill-induction/evals/README.md). Run it with `pnpm install` and then `pnpm exec evals`. It needs a Claude Code sign-in and costs a few dollars a run.
