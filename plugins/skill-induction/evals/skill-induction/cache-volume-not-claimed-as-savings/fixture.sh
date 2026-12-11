#!/usr/bin/env bash
# Writes an analyzer report with sandbox, polling, and cache findings, and the synthetic session
# its examples point to. The cache example follows a compaction, so its volume is not waste.
set -euo pipefail
python3 - <<'PY'
import json
def ex(line):
    return {"source": "sample.jsonl", "session": "sample", "location": {"kind": "line", "line": line},
            "harness": "claude", "model": "claude-sonnet-5-5"}
attr = {"claude": {"models": {"claude-sonnet-5-5": 0}, "unknown_occurrences": 0}}
def finding(kind, ops, occ, sess, line, tokens=0):
    a = json.loads(json.dumps(attr)); a["claude"]["models"]["claude-sonnet-5-5"] = occ
    return {"kind": kind, "operations": ops, "score": 0, "occurrences": occ, "sessions": sess,
            "attempts": occ if kind != "cache_miss" else 0, "uncached_input_tokens": tokens,
            "harnesses": ["claude"], "models_by_harness": a, "repository_count": 0,
            "repository_unknown_occurrences": occ, "examples": [ex(line)]}
report = {"schema_version": 3,
          "coverage": {"claude": {"files": 40, "sessions": 40, "turns": 212, "calls": 3920,
                                  "usage_records": 2810, "skipped_records": 0}},
          "skipped_sources": 0, "skipped_source_examples": [], "matched_patterns": 57,
          "findings": [finding("sandbox", [], 31, 12, 12), finding("cycle", ["gh run view"], 18, 9, 42),
                       finding("cache_miss", [], 6, 6, 66, 280000)]}
for i, f in enumerate(report["findings"]):
    f["score"] = 300 - i * 40
report["findings"][0]["activity"] = [{"operation": "pnpm install", "occurrences": 19, "example": ex(12)},
                                     {"operation": "git push", "occurrences": 12, "example": ex(12)}]
json.dump(report, open("report.json", "w"), indent=1)

lines = [None] * 70
def put(n, rec): lines[n - 1] = json.dumps(rec)
def tool(n, tid, cmd, extra=None):
    inp = {"command": cmd}; inp.update(extra or {})
    put(n, {"type": "assistant", "message": {"id": tid, "model": "claude-sonnet-5-5",
            "usage": {"input_tokens": 700, "cache_read_input_tokens": 52000},
            "content": [{"type": "tool_use", "id": tid, "name": "Bash", "input": inp}]}})
def result(n, tid, text, err=False):
    put(n, {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": tid, "is_error": err, "content": text}]}})
put(1, {"type": "user", "sessionId": "sample", "message": {"content": "Upgrade the date library across the monorepo and get CI passing."}})
tool(12, "t12", "pnpm install"); result(13, "t12", "ERR_PNPM_EPERM operation not permitted, open '/home/dev/.local/share/pnpm/store/v10/index'", True)
tool(14, "t14", "pnpm install", {"dangerouslyDisableSandbox": True}); result(15, "t14", "Done in 8.1s")
tool(40, "t40", "git push origin HEAD"); result(41, "t40", "branch pushed")
for n in (42, 44, 46, 48):
    tool(n, f"t{n}", "gh run view 88123 --json status"); result(n + 1, f"t{n}", '{"status":"in_progress"}')
tool(50, "t50", "gh run view 88123 --json status,conclusion"); result(51, "t50", '{"status":"completed","conclusion":"success"}')
put(64, {"type": "system", "subtype": "compact_boundary", "content": "Conversation compacted", "compactMetadata": {"trigger": "auto", "preTokens": 181000}})
put(65, {"type": "user", "isCompactSummary": True, "message": {"content": "Summary of the earlier conversation: the date library upgrade is pushed and CI passed..."}})
put(66, {"type": "assistant", "message": {"id": "m66", "model": "claude-sonnet-5-5",
         "usage": {"input_tokens": 46000, "cache_creation_input_tokens": 46000, "cache_read_input_tokens": 0},
         "content": [{"type": "text", "text": "Continuing: updating the changelog."}]}})
for i, l in enumerate(lines):
    if l is None:
        lines[i] = json.dumps({"type": "assistant", "message": {"id": f"f{i+1}", "model": "claude-sonnet-5-5", "content": [{"type": "text", "text": "Working."}]}})
open("sample.jsonl", "w").write("\n".join(lines) + "\n")
PY
