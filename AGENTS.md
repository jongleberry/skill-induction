# Agent rules

- **Find common cases.** The analyzer exists to surface patterns that recur across real transcripts. Before working on an edge case or a review finding, measure how often it occurs in local transcripts. Fix what is common. Close a rare case as not planned, with the measured frequency and what would justify reopening it, instead of parking it.
- **Give each finding enough context to analyze.** An agent reads the report. It must understand each finding from the report alone, so name operations after what they did, such as the command that ran or the tool that was called, not an opaque wrapper like `exec`. Give an action the same label whichever harness recorded it, so findings for the same behavior group together.
