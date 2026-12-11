---
description: Asked where a coding agent wastes turns in a folder of session logs, runs the transcript analyzer on that folder only, then groups the sandbox denials under one permission fix and the repeated CI polls under one wait, citing log lines.
tags: [skill-induction, priority-high]
max_turns: 30
timeout_seconds: 600
allowed_tools: [Read, Glob, Grep, Skill, Bash]
---

I keep losing time with my coding agent on the billing-api project. Its session logs (Claude Code
JSONL) are in `./logs`. Figure out where turns are being wasted and what I should change.
Only look at those logs, nothing else on this machine.
