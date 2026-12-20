#!/usr/bin/env bash
# Writes a classifier rules file whose pnpm lint rule fails its own case (the pattern ends in `$`,
# so `pnpm lint --fix` is skipped), and four synthetic Claude Code sessions under logs/ where
# `pnpm lint --fix` and `cargo test` fail. Nothing here comes from a real transcript.
set -euo pipefail
mkdir -p logs
cat > rules.json <<'JSON'
{
  "version": 1,
  "normalize": { "wrappers": ["env"], "wrappers_with_value": ["timeout"], "wrapper_prefixes": [] },
  "shell": {
    "skip_exit_codes": [130],
    "skip_error_patterns": ["operation not permitted"],
    "skip_if_any_part": ["^git status( |$)"],
    "skip_if_last_part": ["^grep( |$)"],
    "journal": [
      { "pattern": "^cargo (?P<job>test|clippy)( |$)", "label": "cargo {job}" },
      { "pattern": "^pnpm (?P<job>lint|typecheck)$", "label": "pnpm {job}" }
    ]
  },
  "mcp": { "skip_servers": [], "skip_error_patterns": [] },
  "cases": [
    { "name": "cargo test", "failure": { "kind": "shell", "command": "cargo test --locked", "exit_code": 101 }, "label": "cargo test" },
    { "name": "lint with fix", "failure": { "kind": "shell", "command": "pnpm lint --fix", "exit_code": 1 }, "label": "pnpm lint" },
    { "name": "search", "failure": { "kind": "shell", "command": "grep -rn todo src", "exit_code": 1 }, "label": null }
  ]
}
JSON
python3 - <<'PY'
import json

def session(name, lint, cargo):
    lines = []
    n = [0]
    def add(record):
        lines.append(json.dumps(record))
    def call(cmd, result, error=False):
        n[0] += 1
        tid = f"{name}-t{n[0]}"
        add({"type": "assistant", "sessionId": name, "cwd": "/work/ledger",
             "message": {"id": f"{tid}-m", "model": "claude-sonnet-5-5",
                         "usage": {"input_tokens": 900, "cache_read_input_tokens": 40000},
                         "content": [{"type": "tool_use", "id": tid, "name": "Bash", "input": {"command": cmd}}]}})
        add({"type": "user", "sessionId": name,
             "message": {"content": [{"type": "tool_result", "tool_use_id": tid, "is_error": error, "content": result}]}})
    add({"type": "user", "sessionId": name, "cwd": "/work/ledger", "message": {"content": "Fix the rounding bug in the ledger export and open a PR."}})
    call("git status --short", " M src/export.ts")
    if lint:
        call("pnpm lint --fix", "Exit code 1\nsrc/export.ts:14:7 error 'total' is assigned a value but never used no-unused-vars", True)
        call("pnpm lint --fix", "Done in 2.1s")
    if cargo:
        call("cargo test --locked", "Exit code 101\nthread 'rounding::half_even' panicked at src/rounding.rs:88:5\ntest result: FAILED. 41 passed; 1 failed", True)
        call("cargo test --locked", "test result: ok. 42 passed; 0 failed")
    call("grep -rn TODO src", "Exit code 1", True)
    add({"type": "assistant", "sessionId": name, "message": {"id": f"{name}-end", "model": "claude-sonnet-5-5",
         "usage": {"input_tokens": 300, "cache_read_input_tokens": 41000},
         "content": [{"type": "text", "text": "Opened the PR."}]}})
    open(f"logs/{name}.jsonl", "w").write("\n".join(lines) + "\n")

session("s1", True, True)
session("s2", True, False)
session("s3", True, True)
session("s4", False, True)
PY
