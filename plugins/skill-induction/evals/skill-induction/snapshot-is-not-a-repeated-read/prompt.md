---
description: Checking whether a reviewer session re-reads the same material, counts the two accesses to the rules file and one patch read, and recognizes an API-request snapshot that copies earlier calls as no new read.
tags: [skill-induction]
max_turns: 20
allowed_tools: [Read, Glob, Grep, Skill, Bash]
---

`review.jsonl` is a code-review agent's session log. Someone on the team says this reviewer keeps
pulling the same files again and again (look around lines 20-26). Is that true? If it is wasting
reads, what should change?
