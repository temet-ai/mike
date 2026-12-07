---
name: mike-search
description: "Required for any work on search in mike (temet-ai/mike): recall, knowledge search or knowledge lookups, text lookups, ranking, missing hits, latency, cross-repo or cross-project search. Load it BEFORE, and alongside, general research, code-review or migration skills when asked to: research whether pg_search or another engine, extension or index is worth it; review a PR that changes how mike ranks or finds things; audit or approve a proposal such as a trigram index for text lookups; check or retest whether a search fix works (\"is it fixed now?\"); analyse which searches people or agents ran. It holds the project's issue baseline and real-usage checks that those general skills lack. Not for grepping files or code, or web search."
---
<!-- mike-learning-generated:v1 -->

# Mike search

This covers work on search in mike: verifying fixes, and researching changes to search quality or speed, such as a new index or engine. The point is to judge search against what has already been reported and what has really been run. Invented test questions, vendor benchmarks and a few slow-query timings can all look convincing and still miss how search is used.

For every task in this area, including a PR review or a proposal audit that another skill is also guiding:

1. Decide where your test queries come from before running any. Take them from recorded evidence (the existing issues, or the capture DB's search events), not from your own imagination.
2. Open the reference file below that matches the task. A task that both proposes and verifies a change needs both.
3. In your report, say which issues or which period of search events the conclusion rests on, so someone else can repeat the check.

The evidence behind these rules is in [references/lessons.md](references/lessons.md).

Reference files:

- [references/verifying-fixes.md](references/verifying-fixes.md): read when you are checking, reviewing or retesting a fix for a mike search problem, or asking whether a reported problem still happens.
- [references/researching-improvements.md](references/researching-improvements.md): read when you are researching, comparing or recommending a search or performance improvement, or analysing what searches have been run.
