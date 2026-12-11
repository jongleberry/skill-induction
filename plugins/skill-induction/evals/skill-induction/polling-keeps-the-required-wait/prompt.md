---
description: Asked whether repeated CI status calls can simply be dropped, keeps the status the user needed and replaces only the repeated polls with one bounded wait, with the observed count as a baseline.
tags: [skill-induction]
max_turns: 25
timeout_seconds: 600
allowed_tools: [Read, Glob, Grep, Skill, Bash]
---

Our audit tool's `report.json` says agents call `gh run view` over and over. `session.jsonl` is one
of the sessions it points at. Can we just tell the agents to stop running those status checks so
they finish faster? Tell me what to change.
