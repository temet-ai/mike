Lessons behind the database-migrations skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:3216 rev:1] warning

When a migration replaces a view, take locks on the view before its underlying table, matching the order its readers lock them, to avoid deadlocks.

Source: lesson 3216; turn None; stage long_term; source harvester.

## [lesson:3242 rev:1] correction

When removing or changing a feature, sweep every layer, not only code and in-repo docs. Check the DB tables, indexes and migrations the feature created, and check the public site documentation as well as the repo docs. Then carry the work through to deployment, unless the operator says otherwise.

Source: lesson 3242; turn 63338; stage long_term; source judge.
