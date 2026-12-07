# Verifying fixes

Read this when you are checking, reviewing or retesting a fix for a mike search problem, or asking whether a reported problem still happens.

Use the existing search issues in `temet-ai/mike` as the baseline: #137-#146 and #128-#132. They record problems that were actually observed, with the queries that showed them. A new question you make up may pass while the reported one still fails, and it gives no before-and-after comparison.

1. Read the issues that the fix touches, including their comments. For each issue number:

   ```sh
   gh issue view <number> --repo temet-ai/mike --comments
   ```

2. Collect the queries quoted in each issue's evidence, with what the issue says went wrong.
3. Replay those queries as written against the fixed version. Do not reword or simplify them: the wording may be what triggers the fault.
4. Compare each result with the behaviour recorded in the issue, and report per issue and per query whether the problem is gone, unchanged or changed.
5. If an issue's evidence has no query you can replay, or you could not run one, say so. Do not substitute an invented question and count it as verification.

When a change could affect search broadly (ranking, indexing, the engine), replay the evidence from all the listed issues, not only the one the change was written for, because a fix for one can disturb another. If newer search issues exist beyond these ranges, treat the listed ones as the baseline and mention the newer ones.

Replayed queries are test traffic. Keep them out of any later analysis of real usage (see the researching reference).

Lessons: 3026.
