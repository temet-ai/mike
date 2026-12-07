# Locking and constraints

Read this when you are writing or reviewing a migration that adds a constraint to a large table, replaces a view, or locks more than one object.

Add NOT NULL constraints to large tables (for example requests.requests) in two steps. First add the constraint as NOT VALID, which is quick and takes only a brief lock. Then run VALIDATE CONSTRAINT as its own separate statement. Keeping the validation separate means the exclusive lock is released before the full table scan, so writers are not blocked while the scan runs. A single statement that adds and scans holds the lock for the whole scan.

When a migration replaces a view, take locks on the view before its underlying table. Readers lock them in that order, and taking them in the opposite order can deadlock. When reviewing, check the lock order in every statement that touches both a view and its base table, and compare it with how the readers acquire locks.

Review checklist: for each constraint on a large table, is it NOT VALID followed by a separate VALIDATE? For each view replacement, is the view locked before the table?

Lessons: 2359, 3216.
