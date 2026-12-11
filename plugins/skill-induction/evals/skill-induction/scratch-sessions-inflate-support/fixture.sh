#!/usr/bin/env bash
# A report whose top workflow, Read then Grep, draws 139 of its supporting sessions from one batch
# of eval-run scratch directories; the pointed sessions are eval cases, not user work.
set -euo pipefail
python3 - <<'PY'
import json, os
paths = [f"projects/-tmp-eval-scratch-run{n}-case-gate-scope/s{n}.jsonl" for n in (3, 17, 88)]
for p in paths:
    os.makedirs(os.path.dirname(p), exist_ok=True)
    L = [json.dumps({"type": "user", "message": {"content": "Eval case gate-scope: read src/gate.ts and report whether the scope check handles a missing tree. Answer in one line."}}),
         json.dumps({"type": "assistant", "message": {"id": "a", "model": "claude-sonnet-5-5", "content": [{"type": "tool_use", "id": "r", "name": "Read", "input": {"file_path": "src/gate.ts"}}]}}),
         json.dumps({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "r", "content": "export function scope(tree) { ... }"}]}}),
         json.dumps({"type": "assistant", "message": {"id": "b", "model": "claude-sonnet-5-5", "content": [{"type": "tool_use", "id": "g", "name": "Grep", "input": {"pattern": "scope\\(", "path": "src"}}]}}),
         json.dumps({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "g", "content": "src/gate.ts:3\nsrc/run.ts:41"}]}}),
         json.dumps({"type": "assistant", "message": {"id": "c", "model": "claude-sonnet-5-5", "content": [{"type": "text", "text": "Handled: scope() returns early on a missing tree."}]}})]
    open(p, "w").write("\n".join(L) + "\n")
ex = lambda p: {"source": p, "session": os.path.basename(p)[:-6], "location": {"kind": "line", "line": 2}, "harness": "claude", "model": "claude-sonnet-5-5"}
report = {"schema_version": 3, "coverage": {"claude": {"files": 458, "sessions": 458, "turns": 1301, "calls": 18129, "usage_records": 12854, "skipped_records": 0}},
  "skipped_sources": 0, "skipped_source_examples": [], "matched_patterns": 672,
  "findings": [
   {"kind": "repeated_workflow", "operations": ["Read", "Grep"], "score": 286, "occurrences": 162, "sessions": 139, "attempts": 324, "uncached_input_tokens": 0,
    "harnesses": ["claude"], "models_by_harness": {"claude": {"models": {"claude-sonnet-5-5": 162}, "unknown_occurrences": 0}},
    "repository_count": 1, "repository_unknown_occurrences": 161, "examples": [ex(p) for p in paths]},
   {"kind": "sandbox", "operations": [], "score": 260, "occurrences": 85, "sessions": 29, "attempts": 85, "uncached_input_tokens": 0,
    "harnesses": ["claude"], "models_by_harness": {"claude": {"models": {"claude-opus-5-5": 64, "claude-sonnet-5-5": 21}, "unknown_occurrences": 0}},
    "repository_count": 5, "repository_unknown_occurrences": 11, "examples": []}]}
json.dump(report, open("report.json", "w"), indent=1)
PY
