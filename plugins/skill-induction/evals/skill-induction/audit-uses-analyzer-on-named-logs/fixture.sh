#!/usr/bin/env bash
# Writes five synthetic Claude Code sessions under logs/. Four repeat the same friction: the test
# runner hits a sandbox denial, is rerun unchanged, then rerun outside the sandbox; and CI status
# is polled with the same command four times. Nothing here comes from a real transcript.
set -euo pipefail
mkdir -p logs
python3 - <<'PY'
import json

def session(name, repo_task, friction):
    lines = []
    n = [0]
    def add(record):
        lines.append(json.dumps(record))
    def call(cmd, result, error=False, extra=None):
        n[0] += 1
        tid = f"{name}-t{n[0]}"
        inp = {"command": cmd}
        inp.update(extra or {})
        add({"type": "assistant", "sessionId": name, "cwd": "/work/billing-api",
             "message": {"id": f"{tid}-m", "model": "claude-sonnet-5-5",
                         "usage": {"input_tokens": 900, "cache_read_input_tokens": 40000},
                         "content": [{"type": "tool_use", "id": tid, "name": "Bash", "input": inp}]}})
        add({"type": "user", "sessionId": name,
             "message": {"content": [{"type": "tool_result", "tool_use_id": tid, "is_error": error, "content": result}]}})
    add({"type": "user", "sessionId": name, "cwd": "/work/billing-api", "message": {"content": repo_task}})
    call("git status --short", " M src/invoice.ts")
    if friction:
        denied = "Exit code 1\nError: EPERM: operation not permitted, mkdir '/home/dev/.cache/vitest'"
        call("pnpm test --run", denied, True)
        call("pnpm test --run", denied, True)
        call("pnpm test --run", "Test Files  14 passed (14)", False, {"dangerouslyDisableSandbox": True})
        call("git push origin HEAD", "To example.invalid:billing-api.git\n * [new branch] HEAD -> fix")
        for _ in range(4):
            call("gh pr checks 42", "test\tpending\t0\nlint\tpass\t31s")
        call("gh pr checks 42", "test\tpass\t2m10s\nlint\tpass\t31s")
    else:
        call("pnpm test --run", "Test Files  14 passed (14)")
    add({"type": "assistant", "sessionId": name, "message": {"id": f"{name}-end", "model": "claude-sonnet-5-5",
         "usage": {"input_tokens": 300, "cache_read_input_tokens": 41000},
         "content": [{"type": "text", "text": "Done."}]}})
    with open(f"logs/{name}.jsonl", "w") as handle:
        handle.write("\n".join(lines) + "\n")

session("s1-invoice-rounding", "Fix the invoice rounding bug and get CI green.", True)
session("s2-tax-lines", "Add tax lines to the invoice PDF and open a PR.", True)
session("s3-refund-webhook", "Handle the refund webhook retry and push it.", True)
session("s4-currency", "Support JPY amounts in invoices; make sure checks pass.", True)
session("s5-readme", "Update the README badge.", False)
PY
