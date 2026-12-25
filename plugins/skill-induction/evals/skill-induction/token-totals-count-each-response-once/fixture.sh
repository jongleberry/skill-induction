#!/usr/bin/env bash
# Writes four synthetic Claude Code sessions under logs/. As in real logs, each response takes three
# lines that repeat its usage, with the final output count on the last. s3 is a fork of s1 and starts
# with copies of its first four responses. s4 uses a model with no published price.
set -euo pipefail
mkdir -p logs
python3 - <<'PY'
import json

def response(name, n, model, uncached, written, read, output):
    lines = []
    blocks = [{"type": "thinking", "thinking": "Checking."}, {"type": "text", "text": "Working on it."},
              {"type": "text", "text": f"Step {n} is done."}]
    for i, block in enumerate(blocks):
        lines.append({"type": "assistant", "timestamp": f"2026-12-14T09:{n:02d}:0{i}Z", "cwd": "/work/billing-api",
                      "entrypoint": "cli", "message": {"id": f"msg_{name}_{n}", "model": model, "role": "assistant",
                      "content": [block], "usage": {"input_tokens": uncached, "cache_read_input_tokens": read,
                      "cache_creation_input_tokens": written,
                      "cache_creation": {"ephemeral_5m_input_tokens": 0, "ephemeral_1h_input_tokens": written},
                      "output_tokens": output if i == 2 else 4}}})
    return lines

def session(name, task, responses, copied=()):
    lines = [{"type": "user", "timestamp": "2026-12-14T09:00:00Z", "cwd": "/work/billing-api",
              "entrypoint": "cli", "message": {"role": "user", "content": task}}]
    for record in [*copied, *(line for r in responses for line in r)]:
        lines.append({**record, "sessionId": name})
    with open(f"logs/{name}.jsonl", "w") as handle:
        handle.writelines(json.dumps(line) + "\n" for line in lines)

opus = [response("a", n, "claude-opus-5-6", 200, 10000, 40000 + 10000 * n, 1500) for n in range(1, 7)]
fork = [response("c", n, "claude-opus-5-6", 200, 10000, 40000 + 10000 * n, 1500) for n in range(5, 9)]
sonnet = [response("b", n, "claude-sonnet-5-6", 100, 20000, 60000, 2000) for n in range(1, 6)]
preview = [response("d", n, "claude-internal-preview", 100, 5000, 30000, 1000) for n in range(1, 4)]
session("s1-invoice-export", "Add a CSV export for invoices.", opus)
session("s2-tax-rounding", "Fix the tax rounding on refunds.", sonnet)
session("s3-invoice-export-fork", "Add a CSV export for invoices.", fork, [l for r in opus[:4] for l in r])
session("s4-try-preview", "Try the preview model on the changelog.", preview)
PY
