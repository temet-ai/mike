# Triage and causes

Read this when something was flagged, or you are looking for duplicates, grouping or ranking causes, choosing what to investigate, checking what is already in hand, or commenting repeats.

## Match before treating anything as new

Compare the problem with known open problems, findings and filed issues first. A match is another occurrence of the known one, and it raises that one's priority. It is not a new problem, so do not open a second issue for it.

The same applies when reviewing filed issues for duplicates: an issue that matches an earlier one is evidence that the earlier one matters more.

## Group into causes

Group problems by resource shape. For checks with `params.group_by=run`, group by the opening run instead.

## Rank by priority, not age

Old does not mean urgent. Rank causes with the `wright.cause_queue` view rather than an ordering of your own:

```sql
SELECT * FROM wright.cause_queue;
```

The view scores problems + ln(1 + observations) + days open. Age is one term of the score, so it counts, but it does not decide the order alone. To explain why one cause sits above another, compare those three terms for both.

## Leave alone what is already in hand

Before investigating a cause, check for a finding, a live follow-up or a remedy. Any one of them means do not investigate it again, because that repeats work already done or under way. Comment its repeats on the existing issue, at most once a day, so the recurrence is recorded without burying the issue.

When reviewing triage, look for duplicate issues, re-investigated causes, ordering by age alone, and more than one repeat comment per day on an issue.

Lessons: 2677, 2678, 2730, 2731.
