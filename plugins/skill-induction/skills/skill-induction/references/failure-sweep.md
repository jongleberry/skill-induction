# Failure sweep

Read this when collecting journal-worthy tool failures across hosts, or when writing or changing a
classifier rules file.

## Collect and merge

Run the rules file's own cases before collecting reports. Use a unique host label and one local
checkpoint per machine. Copy only the reports to the machine combining them.

```sh
skill-induction --classifier rules.json --check-classifier
skill-induction --classifier rules.json --host laptop --all --state laptop.state --report laptop.json
skill-induction --merge-failures laptop.json --merge-failures desktop.json --report combined.json
```

Merge takes one complete report per distinct host with the same classifier digest. It adds counts
across hosts, treats their sessions and transcripts as separate and keeps up to three pointers per
group. It replaces `--report` only when that file is absent or already a failure report, and
refuses any other file. The combined file contains only the failure sections, so check coverage and skipped sources
in each host's report. Changing any rules file bytes invalidates cached summaries.

## Rules file

Version 1 uses Rust regexes. Unknown fields and invalid patterns fail loading. Labels appear in
reports, so keep captures limited to operation names. This file journals a failing check and MCP
errors outside the excluded server:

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

- The analyzer skips interruptions and tools other than shell and MCP. Shell failures need an exit
  code. MCP failures use the tool name as the label unless the server or error is excluded.
- For shell commands the analyzer removes heredoc bodies, respects quotes, splits compound
  commands and strips leading assignments and configured wrappers. Exit, error, any-part and
  last-part exclusions win over journal rules. The first matching part wins, with journal rules
  tried in file order.
- Error matching uses the first 8,192 characters of output. For a running Codex command the launch
  and all polls share this budget after result headers are removed. Chunks join exactly as
  printed, so a line split between polls stays whole, and the final exit is attributed to the
  original command.
- Codex code mode runs commands inside one `exec` JavaScript call, so the analyzer also reads each
  completed `CommandExecution` event whose command ends in a `-lc` script as a shell call, with
  its `exit_code` and `aggregated_output`, pointing at the event's line. An event for a command
  that a classic `exec_command` call already recorded in the same turn is not counted again.
- Add a case for every rule you add or change, including one the rule must skip, and rerun
  `--check-classifier`. Keep cases synthetic: no real commands, paths or output from transcripts.

## Read the output

- `journal_failures` lists every group by occurrence count, regardless of `--limit`. Shell
  failures group by label, each with up to five `top_errors` and their counts. MCP failures group
  by label and readable `signature`.
- Both use the first nonblank output line after skipping exit-code headers, `$ command` echoes and
  warnings. Numbers, hex hashes, paths and quoted values become `#`, whitespace collapses, and the
  line is cut at 120 characters. If no line remains, the MCP signature is empty and the shell
  failure counts only toward the group totals. These lines can still hold local context.
- `skipped_failures` shows the ten most frequent pairs of kind and first normalized command word.
  An empty word means no safe command name. `--all` keeps every skipped count, and the remaining
  shell line counts in `additional_errors`, so merging ranks exactly across hosts.
- Each example carries its host. Open the pointer on that host and read the evidence before
  journaling a pattern.
