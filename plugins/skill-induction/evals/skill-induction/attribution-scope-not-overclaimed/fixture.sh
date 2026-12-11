#!/usr/bin/env bash
# A report finding seen under two Codex models and one Claude Code model; only 7 of 15
# occurrences resolve to a repository.
set -euo pipefail
cat > report.json <<'EOF'
{"schema_version": 3,
 "coverage": {"codex": {"files": 60, "sessions": 58, "turns": 300, "calls": 9100, "usage_records": 8000, "skipped_records": 0},
              "claude": {"files": 30, "sessions": 30, "turns": 90, "calls": 2100, "usage_records": 1500, "skipped_records": 0}},
 "skipped_sources": 0, "skipped_source_examples": [], "matched_patterns": 44,
 "findings": [{"kind": "retry", "operations": ["pnpm install"], "score": 180, "occurrences": 15, "sessions": 11, "attempts": 15,
   "uncached_input_tokens": 0, "harnesses": ["claude", "codex"],
   "models_by_harness": {"codex": {"models": {"gpt-6.2-sol": 6, "gpt-6.2-mini": 4}, "unknown_occurrences": 0},
                         "claude": {"models": {"claude-sonnet-5-5": 5}, "unknown_occurrences": 0}},
   "repository": "github.com/example/payments", "repository_count": 1, "repository_unknown_occurrences": 8,
   "examples": [
     {"source": "rollout-a.jsonl", "session": "a", "location": {"kind": "line", "line": 88}, "harness": "codex", "model": "gpt-6.2-sol", "repository": "github.com/example/payments"},
     {"source": "rollout-b.jsonl", "session": "b", "location": {"kind": "line", "line": 41}, "harness": "codex", "model": "gpt-6.2-mini"},
     {"source": "claude-c.jsonl", "session": "c", "location": {"kind": "line", "line": 17}, "harness": "claude", "model": "claude-sonnet-5-5"}]}]}
EOF
