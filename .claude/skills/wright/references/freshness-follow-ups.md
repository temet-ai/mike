# Freshness follow ups

Read this when a follow-up, issue or request says a database read has no freshness check or is re-read on every tick.

Do not take the claim at face value. Many reads already keep their result in memory and refresh only when the database announces a change: `guard_steerer()` has since 22 Nov, and `fetch_settings()` since 23 Nov. A caller that looks like it reads every time may be served from memory.

1. Open the persistence function the follow-up names, before changing anything.
2. Check whether it already keeps its result in memory and refreshes only on a database change announcement.
3. If it does, check the `calls` figure in `pg_stat_statements` for its query against the 60-second tick rate:

   ```sql
   SELECT calls, query FROM pg_stat_statements WHERE query ILIKE '%<table the function reads>%';
   ```

   `calls` is cumulative, so compare it over a known interval.
4. If the caching holds up, close the issue as not planned, citing the commits that added it and their tests, so the next reader can verify the answer.
5. Do not add a second check in the caller. The persistence function already owns freshness.

If the function does not cache, or the call count contradicts the caching, the claim is not disproved; carry on from that evidence.

Lessons: 3767.
