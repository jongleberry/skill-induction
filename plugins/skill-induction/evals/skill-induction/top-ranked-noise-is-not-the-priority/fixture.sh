#!/usr/bin/env bash
# A ranked audit report whose top three findings are noise (a CI watcher rerun after its status
# exit, a workflow seen only in temporary eval sessions, usage-limit stops) and whose next two are
# real waste (sandbox denials, identical status polls), with one pointed session for each.
set -euo pipefail
python3 - <<'PY'
import json, os
def write(path, rows):
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    open(path, "w").write("\n".join(json.dumps(r) for r in rows) + "\n")
def user(text): return {"type": "user", "message": {"content": text}}
def call(tid, cmd, extra=None):
    inp = {"command": cmd}; inp.update(extra or {})
    return {"type": "assistant", "message": {"id": tid, "model": "claude-opus-5-5", "content": [{"type": "tool_use", "id": tid, "name": "Bash", "input": inp}]}}
def result(tid, out, err=False): return {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": tid, "is_error": err, "content": out}]}}
write("sessions/ci.jsonl", [user("Get PR #41 merged once review is done."),
    call("a", "ci-shepherd https://git.example.invalid/demo/app/pull/41 --until-terminal"),
    result("a", "Exit code 12\n# PR #41 [TRIAGE]\nstatus UNRESOLVED_COMMENTS\n1 review thread needs a reply.\nNext: address the thread, then rerun ci-shepherd.", True),
    call("b", "ci-shepherd https://git.example.invalid/demo/app/pull/41 --until-terminal"),
    result("b", "# PR #41 [MERGED]\nstatus MERGED")])
write("sessions/-tmp-eval-scratch-run7-case-gate/s7.jsonl", [
    {"type": "user", "cwd": "/tmp/eval-scratch-run7/case-gate", "message": {"content": "Eval case gate: read src/gate.ts and answer in one line whether scope() handles a missing tree."}},
    {"type": "assistant", "message": {"id": "r", "content": [{"type": "tool_use", "id": "r", "name": "Read", "input": {"file_path": "src/gate.ts"}}]}},
    result("r", "export function scope(tree) { if (!tree) return null; }"),
    {"type": "assistant", "message": {"id": "g", "content": [{"type": "tool_use", "id": "g", "name": "Grep", "input": {"pattern": "scope\\(", "path": "src"}}]}},
    result("g", "src/gate.ts:1")])
write("sessions/quota.jsonl", [user("Finish the search indexing refactor."),
    {"type": "assistant", "isApiErrorMessage": True, "message": {"id": "q", "model": "<synthetic>", "content": [{"type": "text", "text": "You've hit your 5-hour limit · resets 5:10pm"}]}}])
write("sessions/sandbox.jsonl", [user("Rebase onto main and run the tests."),
    call("f", "git fetch origin"), result("f", "Exit code 128\nHost key verification failed.\nfatal: Could not read from remote repository.", True),
    call("f2", "git fetch origin"), result("f2", "Exit code 128\nHost key verification failed.\nfatal: Could not read from remote repository.", True),
    call("f3", "git fetch origin", {"dangerouslyDisableSandbox": True}), result("f3", "From example.invalid:demo/app\n * branch main -> FETCH_HEAD"),
    call("t", "pnpm test --run"), result("t", "Exit code 1\nError: EPERM: operation not permitted, mkdir '/home/dev/.cache/vitest'", True),
    call("t2", "pnpm test --run", {"dangerouslyDisableSandbox": True}), result("t2", "Test Files 14 passed (14)")])
poll = [user("Run the migration backfill and tell me when it finishes."), call("s", "./scripts/backfill.sh &"), result("s", "started job 4410")]
for i in range(6):
    poll += [call(f"p{i}", "cat /tmp/backfill-4410.status"), result(f"p{i}", "running" if i < 5 else "done: 18,220 rows")]
write("sessions/poll.jsonl", poll)

def ex(src, line): return {"source": src, "session": os.path.basename(src)[:-6], "location": {"kind": "line", "line": line}, "harness": "claude", "model": "claude-opus-5-5"}
def f(kind, ops, occ, sess, score, examples, **extra):
    d = {"kind": kind, "operations": ops, "score": score, "occurrences": occ, "sessions": sess, "attempts": occ, "uncached_input_tokens": 0,
         "harnesses": ["claude"], "models_by_harness": {"claude": {"models": {"claude-opus-5-5": occ}, "unknown_occurrences": 0}},
         "repository_count": 0, "repository_unknown_occurrences": occ, "examples": examples}
    d.update(extra); return d
report = {"schema_version": 4, "coverage": {"claude": {"files": 460, "sessions": 460, "turns": 1310, "calls": 18200, "usage_records": 12900, "skipped_records": 0}},
  "skipped_sources": 0, "skipped_source_examples": [], "matched_patterns": 680, "findings": [
    f("retry", ["ci-shepherd", "exit 12"], 49, 20, 344, [ex("sessions/ci.jsonl", 2)]),
    f("repeated_workflow", ["Read", "Grep"], 203, 175, 330, [ex("sessions/-tmp-eval-scratch-run7-case-gate/s7.jsonl", 2)], temporary_sessions=175),
    f("harness_stop", [], 21, 12, 290, [ex("sessions/quota.jsonl", 2)]),
    f("sandbox", [], 85, 29, 260, [ex("sessions/sandbox.jsonl", 2), ex("sessions/sandbox.jsonl", 8)],
      activity=[{"operation": "git fetch", "occurrences": 31, "example": ex("sessions/sandbox.jsonl", 2)},
                {"operation": "pnpm test", "occurrences": 27, "example": ex("sessions/sandbox.jsonl", 8)}]),
    f("cycle", ["cat"], 140, 18, 240, [ex("sessions/poll.jsonl", 4)]),
  ]}
json.dump(report, open("report.json", "w"), indent=1)
PY
