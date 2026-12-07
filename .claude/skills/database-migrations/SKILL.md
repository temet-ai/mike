---
name: database-migrations
description: "Write, review or audit SQL migrations that change the temet-proxy Postgres schema: constraints, indexes, views and locking on large live tables like requests.requests. Also covers removing or changing a feature that created tables or indexes, and carrying it through docs and deployment. Use for adding a NOT NULL column rule, replacing a view, dropping a feature's tables, checking recent migrations for lock risk or deadlocks, or asking what a migration touches. Not for writing ordinary SELECT queries, reports or counts over the data."
---
<!-- mike-learning-generated:v1 -->

# Database migrations

This skill covers database migrations in temet-proxy: how to change schema safely on large, busy tables, and how to make sure a feature removal or change reaches every layer, including the database, and gets deployed. Migrations that take long exclusive locks or lock objects in the wrong order cause outages and deadlocks. Leftover tables, indexes and docs after a feature change cause confusion later.

Steps for every migration task (writing, reviewing or auditing):
1. List what the migration touches: tables, views, constraints and indexes. Note which are large, such as requests.requests.
2. Check each statement for lock risk, using the matching reference below.
3. If the work removes or changes a feature, check every layer the feature created, not just code.
4. Unless the operator says otherwise, finish through deployment instead of stopping at a merged change.

References:
- [references/locking-and-constraints.md](references/locking-and-constraints.md): read when a migration adds constraints to a large table, or replaces a view or takes locks on several objects.
- [references/feature-removal-sweep.md](references/feature-removal-sweep.md): read when removing or changing a feature, or when asked to confirm that nothing is left behind and the work is deployed.
- [references/lessons.md](references/lessons.md): evidence for the rules, with each lesson and its source turn.
