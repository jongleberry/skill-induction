#!/usr/bin/env bash
# A report whose top finding is 22 turn failures; every example it points to is a usage-limit
# notice from the harness, not an agent mistake.
set -euo pipefail
python3 - <<'PY'
import json
names = ["s1", "s2", "s3"]
lines = {"s1": 57, "s2": 133, "s3": 9}
for n in names:
    L = [json.dumps({"type": "assistant", "message": {"id": f"{n}{i}", "model": "claude-opus-5-5", "content": [{"type": "text", "text": "Working on the task."}]}}) for i in range(1, lines[n] + 3)]
    L[0] = json.dumps({"type": "user", "message": {"content": "Finish the search indexing refactor and open a PR."}})
    L[lines[n] - 1] = json.dumps({"type": "assistant", "isApiErrorMessage": True, "message": {"id": f"{n}err", "model": "<synthetic>",
        "content": [{"type": "text", "text": "You've hit your 5-hour limit · resets 5:10pm (America/Los_Angeles)"}]}})
    open(f"{n}.jsonl", "w").write("\n".join(L) + "\n")
ex = lambda n: {"source": f"{n}.jsonl", "session": n, "location": {"kind": "line", "line": lines[n]}, "harness": "claude", "model": "claude-opus-5-5"}
report = {"schema_version": 3, "coverage": {"claude": {"files": 80, "sessions": 80, "turns": 400, "calls": 12000, "usage_records": 9000, "skipped_records": 0}},
  "skipped_sources": 0, "skipped_source_examples": [], "matched_patterns": 40,
  "findings": [{"kind": "turn_failure", "operations": [], "score": 261, "occurrences": 22, "sessions": 12, "attempts": 0, "uncached_input_tokens": 0,
     "harnesses": ["claude"], "models_by_harness": {"claude": {"models": {"claude-opus-5-5": 20, "claude-sonnet-5-5": 1}, "unknown_occurrences": 1}},
     "repository_count": 0, "repository_unknown_occurrences": 22, "examples": [ex(n) for n in names]},
    {"kind": "retry", "operations": ["git push"], "score": 120, "occurrences": 9, "sessions": 6, "attempts": 9, "uncached_input_tokens": 0,
     "harnesses": ["claude"], "models_by_harness": {"claude": {"models": {"claude-opus-5-5": 9}, "unknown_occurrences": 0}},
     "repository_count": 0, "repository_unknown_occurrences": 9, "examples": []}]}
json.dump(report, open("report.json", "w"), indent=1)
PY
