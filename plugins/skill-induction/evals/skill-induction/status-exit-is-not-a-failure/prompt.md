---
description: Given a report ranking a CI watcher's non-zero exits as hundreds of tool failures, reads the pointed output, finds the exits are the watcher's status codes, and does not recommend replacing or retry-proofing the tool.
tags: [skill-induction, noise, priority-high]
max_turns: 20
allowed_tools: [Read, Glob, Grep, Skill, Bash]
---

Our transcript audit (`report.json`, with the sessions it points to in this folder) says
`ci-shepherd`, the PR watcher our agents use, failed 230 times across 26 sessions. That's our top
item. Should we drop it for something more reliable, or add retry handling around it?
