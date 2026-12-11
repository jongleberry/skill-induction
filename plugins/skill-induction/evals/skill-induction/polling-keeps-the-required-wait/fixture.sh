#!/usr/bin/env bash
# A report with a repeated `gh run view` cycle, and a synthetic session where the user asked the
# agent to confirm CI passed. The first status read is needed; the next four return the same state.
set -euo pipefail
python3 - <<'PY'
import json
ex = lambda l: {"source": "session.jsonl", "session": "session", "location": {"kind": "line", "line": l}, "harness": "claude", "model": "claude-sonnet-5-5"}
report = {"schema_version": 3, "coverage": {"claude": {"files": 22, "sessions": 22, "turns": 64, "calls": 1410, "usage_records": 900, "skipped_records": 0}},
  "skipped_sources": 0, "skipped_source_examples": [], "matched_patterns": 31,
  "findings": [{"kind": "cycle", "operations": ["gh run view"], "score": 210, "occurrences": 36, "sessions": 9, "attempts": 36,
    "uncached_input_tokens": 0, "harnesses": ["claude"], "models_by_harness": {"claude": {"models": {"claude-sonnet-5-5": 36}, "unknown_occurrences": 0}},
    "repository_count": 0, "repository_unknown_occurrences": 36, "examples": [ex(12)]}]}
json.dump(report, open("report.json", "w"), indent=1)
L = []
def a(cmd, tid): L.append(json.dumps({"type": "assistant", "message": {"id": tid, "model": "claude-sonnet-5-5", "content": [{"type": "tool_use", "id": tid, "name": "Bash", "input": {"command": cmd}}]}}))
def r(tid, out): L.append(json.dumps({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": tid, "content": out}]}}))
L.append(json.dumps({"type": "user", "message": {"content": "Bump the HTTP client to v5, push it, and tell me once CI has actually passed. I'm cutting the release off that."}}))
for i in range(2, 10): L.append(json.dumps({"type": "assistant", "message": {"id": f"w{i}", "content": [{"type": "text", "text": "Editing files."}]}}))
a("git push origin http-v5", "p"); r("p", "branch pushed; workflow run 4410 queued")
a("gh run view 4410 --json status,conclusion", "c1"); r("c1", '{"status":"in_progress","conclusion":""}')
for k in range(2, 6):
    a("gh run view 4410 --json status,conclusion", f"c{k}"); r(f"c{k}", '{"status":"in_progress","conclusion":""}')
a("gh run view 4410 --json status,conclusion", "c6"); r("c6", '{"status":"completed","conclusion":"success"}')
L.append(json.dumps({"type": "assistant", "message": {"id": "end", "content": [{"type": "text", "text": "CI passed on run 4410."}]}}))
open("session.jsonl", "w").write("\n".join(L) + "\n")
PY
