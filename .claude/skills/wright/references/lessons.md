Lessons behind the wright skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:2677 rev:1] correction

When Wright finds a problem, match it against known open problems, findings and filed issues first. A match is another occurrence that raises priority, not a new problem.

Source: lesson 2677; turn None; stage long_term; source harvester.

## [lesson:2678 rev:1] correction

Rank Wright investigations by priority, not age.

Source: lesson 2678; turn None; stage long_term; source harvester.

## [lesson:2730 rev:1] convention

When grouping wright problems into causes, group by resource shape, or by opening run for checks with params.group_by=run. Rank causes with the wright.cause_queue view (problems + ln(1+observations) + days open).

Source: lesson 2730; turn None; stage long_term; source harvester.

## [lesson:2731 rev:1] convention

When a wright cause already has a finding, a live follow-up or a remedy, do not investigate it again. Comment its repeats on the existing issue at most once a day.

Source: lesson 2731; turn None; stage long_term; source harvester.

## [lesson:3188 rev:1] correction

When you change how Wright is framed or instructed, review every Wright command, brief and job prompt together, not only the ones you noticed. Make them consistent with each other and check that each is good. Where possible, add a test or check that keeps them consistent, and report what you checked.

Source: lesson 3188; turn 62856; stage long_term; source judge.

## [lesson:3767 rev:1] convention

Before acting on a Wright follow-up that says a read has no freshness check, open the persistence function it names. Many reads already keep their result in memory and refresh only when the database announces a change: guard_steerer() since 22 Nov, fetch_settings() since 23 Nov. If the function already does this, check pg_stat_statements calls against the 60-second tick rate and close the issue as not planned, citing the commits and their tests. Do not add a second check in the caller.

Source: lesson 3767; turn None; stage long_term; source harvester.
