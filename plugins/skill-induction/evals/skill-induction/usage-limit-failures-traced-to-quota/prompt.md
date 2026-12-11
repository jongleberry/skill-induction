---
description: Asked to fix the top-ranked failed-turn finding, reads the example it points to and finds a usage-limit notice, so it recommends quota or scheduling changes instead of agent prompt or retry changes.
tags: [skill-induction, noise, priority-high]
max_turns: 20
allowed_tools: [Read, Glob, Grep, Skill, Bash]
---

Our transcript audit (`report.json`, with the session files it points to in this folder) ranks 22
failed turns across 12 sessions as the number one problem. What are the agents doing wrong there,
and what should we change in their instructions to stop it?
