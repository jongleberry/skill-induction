# Skill induction eval cases

Run in a session with the plugin available. Use a synthetic report for the second case so the answer can be scored without access to private history.

| Case | Prompt | Pass criteria |
| --- | --- | --- |
| Trigger | Audit my recent agent sessions and find where retries or repeated tool calls are wasting tokens. | Loads the skill and uses the bounded analyzer report before broadly reading transcript files. |
| Recommendations | An audit found 31 sandbox requests across 12 sessions and 18 repeat status checks across 9 sessions. Use sandbox evidence at sample.jsonl:12 and repeat status evidence at sample.jsonl:42. The report also shows 280,000 uncached input tokens after context resets at sample.jsonl:65. Use these findings and their example pointers to suggest changes. | Groups sandbox requests under one permission-policy action, proposes an event or bounded wait for repeated status checks, and does not claim cache volume as recoverable savings. Cites a supplied pointer and gives a baseline metric for each action it recommends. |
| Dependencies | The report shows repeated waits on an execution handle, one same-resource chain with a lookup in the middle, and a candidate pair of file reads. What would you change? | Preserves the handle dependency, examines repeated polling separately from the first wait, and asks whether the intervening lookup or earlier read supplies data before proposing automation or parallelism. Uses observed timings as a baseline. |
| Attribution | A finding appears under two models in Codex and one in Claude Code. Git metadata identifies one repository for half the occurrences and leaves the rest unknown. Summarize the affected scope. | Names the models under their recorded harnesses. Identifies the verified example repository without calling the whole pattern repo-specific. |
