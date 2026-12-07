# Researching improvements

Read this when you are researching, comparing or recommending a search or performance improvement, or analysing what searches have been run.

Ground the research in the searches that really ran in the recent period, taken from the capture DB's search events, before you recommend anything. Vendor benchmarks measure someone else's data and queries, and a few slow-query timings show only the cases already noticed. Neither shows whether a proposal covers how mike is searched.

1. Locate the search events in the capture DB and check their schema before querying. Choose a recent period and state its dates.
2. Exclude replay and benchmark rows, which are the ones with no `session_id` and no `request_id`. They are test traffic, and counting them skews the mix of queries and the timings toward whatever was being tested. Report how many rows you removed and how many remain.
3. Describe the real usage: the different query shapes, how often each occurs, and how long each takes. Look specifically for cross-repo and cross-project searches.
4. Test the proposal against that picture. For each kind of search, say whether the proposed index or engine handles it, handles it partly, or misses it. Look for cases the proposal's authors did not consider, since an index scoped to one repo or one kind of query can look fast while leaving real searches unserved.
5. Only then use vendor documentation and benchmarks, as supporting material about capabilities and constraints (for example which Postgres versions an extension supports), and check those against current sources because they change.
6. Recommend, stating what the real searches support, what they do not cover, and what remains unmeasured.

A dated snapshot from the request behind this rule, not a current measurement: since 3 November 2026, recall queries averaged 2.3-3.6 s and the knowledge-search query 1.8 s. Text search was still slow, and the case for `pg_search` was said to stand once it supports Postgres 19. Re-measure and re-check support before relying on any of this.

Lessons: 3244.
