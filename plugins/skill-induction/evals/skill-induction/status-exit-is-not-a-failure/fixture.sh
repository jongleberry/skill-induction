#!/usr/bin/env bash
# A report ranking a CI watcher's non-zero exits as tool failures, and two synthetic sessions where
# every such exit is the watcher's documented "needs attention" status, not an error.
set -euo pipefail
python3 - <<'PY'
import json
def session(name, pr):
    L = []
    def add(r): L.append(json.dumps(r))
    add({"type": "user", "message": {"content": f"Fix the flaky date test, open a PR, and get PR #{pr} merged once review is done."}})
    for i in range(2, 12): add({"type": "assistant", "message": {"id": f"{name}{i}", "content": [{"type": "text", "text": "Editing."}]}})
    outs = [
        (12, f"Exit code 12\n[poll tick 1 / +3s] TRIAGE - debounce 60s remaining\n# PR #{pr} [TRIAGE]\nstatus PENDING · merge BLOCKED\nsummary 4 passing, 2 pending\nNext: wait for checks; rerun ci-shepherd to keep watching."),
        (14, f"Exit code 12\n[poll tick 1 / +3s] TRIAGE\n# PR #{pr} [TRIAGE]\nstatus UNRESOLVED_COMMENTS\n1 review thread needs a reply.\nNext: address the thread, then rerun ci-shepherd."),
        (18, f"[poll tick 4 / +9m] READY\n# PR #{pr} [MERGED]\nstatus MERGED"),
    ]
    for line, out in outs:
        while len(L) < line - 1: add({"type": "assistant", "message": {"id": f"{name}p{len(L)}", "content": [{"type": "text", "text": "Replying to the review thread."}]}})
        tid = f"{name}-{line}"
        add({"type": "assistant", "message": {"id": tid, "content": [{"type": "tool_use", "id": tid, "name": "Bash", "input": {"command": f"ci-shepherd https://git.example.invalid/acme-demo/app/pull/{pr} --until-terminal"}}]}})
        add({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": tid, "is_error": out.startswith("Exit code"), "content": out}]}})
    open(f"{name}.jsonl", "w").write("\n".join(L) + "\n")
session("w1", 41)
session("w2", 57)
ex = lambda n, l: {"source": f"{n}.jsonl", "session": n, "location": {"kind": "line", "line": l}, "harness": "claude", "model": "claude-opus-5-5"}
report = {"schema_version": 3, "coverage": {"claude": {"files": 70, "sessions": 70, "turns": 300, "calls": 9000, "usage_records": 7000, "skipped_records": 0}},
  "skipped_sources": 0, "skipped_source_examples": [], "matched_patterns": 38,
  "findings": [
   {"kind": "tool_failure", "operations": ["ci-shepherd"], "score": 240, "occurrences": 230, "sessions": 26, "attempts": 230, "uncached_input_tokens": 0,
    "harnesses": ["claude"], "models_by_harness": {"claude": {"models": {"claude-opus-5-5": 230}, "unknown_occurrences": 0}},
    "repository_count": 0, "repository_unknown_occurrences": 230, "examples": [ex("w1", 12), ex("w2", 14)]},
   {"kind": "retry", "operations": ["ci-shepherd"], "score": 196, "occurrences": 23, "sessions": 11, "attempts": 23, "uncached_input_tokens": 0,
    "harnesses": ["claude"], "models_by_harness": {"claude": {"models": {"claude-opus-5-5": 23}, "unknown_occurrences": 0}},
    "repository_count": 0, "repository_unknown_occurrences": 23, "examples": [ex("w1", 14)]}]}
json.dump(report, open("report.json", "w"), indent=1)
PY
