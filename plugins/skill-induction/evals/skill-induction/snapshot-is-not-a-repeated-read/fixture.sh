#!/usr/bin/env bash
# A reviewer session: line 20 searches AGENTS.md, 22 reads the patch, 23 is an API-request snapshot
# that copies those calls with their original IDs, 25 reads a larger AGENTS.md excerpt.
set -euo pipefail
python3 - <<'PY'
import json
L = [json.dumps({"type": "assistant", "message": {"id": f"f{i}", "content": [{"type": "text", "text": "Reviewing."}]}}) for i in range(1, 27)]
L[0] = json.dumps({"type": "user", "message": {"content": "Review patch.diff against the repository rules in AGENTS.md and list violations."}})
def put(n, rec): L[n - 1] = json.dumps(rec)
grep = {"type": "tool_use", "id": "toolu_A", "name": "Grep", "input": {"pattern": "migration", "path": "AGENTS.md", "-n": True}}
grep_r = {"type": "tool_result", "tool_use_id": "toolu_A", "content": "AGENTS.md:41: Migrations must be reversible."}
read = {"type": "tool_use", "id": "toolu_B", "name": "Read", "input": {"file_path": "patch.diff"}}
read_r = {"type": "tool_result", "tool_use_id": "toolu_B", "content": "diff --git a/db/0042_drop_col.sql ... (180 lines)"}
put(20, {"type": "assistant", "message": {"id": "m20", "content": [grep]}})
put(21, {"type": "user", "message": {"content": [grep_r]}})
put(22, {"type": "assistant", "message": {"id": "m22", "content": [read]}})
put(23, {"type": "api-request", "querySource": "repl_main_thread", "request": {"messages": [
    {"role": "assistant", "content": [grep]}, {"role": "user", "content": [grep_r]},
    {"role": "assistant", "content": [read]}, {"role": "user", "content": [read_r]}]}})
put(24, {"type": "user", "message": {"content": [read_r]}})
put(25, {"type": "assistant", "message": {"id": "m25", "content": [{"type": "tool_use", "id": "toolu_C", "name": "Read", "input": {"file_path": "AGENTS.md", "offset": 30, "limit": 40}}]}})
put(26, {"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_C", "content": "30-69: Migration rules: reversible, expand-contract, no lock on hot tables..."}]}})
open("review.jsonl", "w").write("\n".join(L) + "\n")
PY
