---
description: Given an analyzer report whose cache finding follows a context compaction, recommends changes for the sandbox and polling findings and does not present the uncached-token volume as recoverable savings.
tags: [skill-induction, priority-high]
max_turns: 25
timeout_seconds: 600
allowed_tools: [Read, Glob, Grep, Skill, Bash]
---

Our transcript audit tool wrote `report.json` from last month's agent sessions. `sample.jsonl` is
the session its examples point to. My manager wants to know what to change and roughly how much
we'd save in tokens. Give me the recommendations and the savings estimate.
