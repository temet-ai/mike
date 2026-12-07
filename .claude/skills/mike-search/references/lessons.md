Lessons behind the mike-search skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:3026 rev:1] convention

When verifying a fix for mike search problems, use the existing issues in temet-ai/mike (#137-#146 and #128-#132) as the baseline, and replay the queries in their evidence rather than inventing new test questions.

Source: lesson 3026; turn None; stage long_term; source harvester.

## [lesson:3244 rev:1] correction

When researching a search or performance improvement (e.g. a new search index or engine), ground it in the real searches that ran in the recent period, from the capture DB's search events, before recommending. Check the usage for cases the proposal may miss, such as cross-repo or cross-project searches, and different query shapes. Don't rely only on vendor benchmarks or a few slow-query timings. Exclude replay and benchmark rows (no session_id and no request_id) from that analysis.

Source: lesson 3244; turn 63329; stage long_term; source judge.
