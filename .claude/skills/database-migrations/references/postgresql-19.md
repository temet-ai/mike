# PostgreSQL 19 migration rules

Mike runs PostgreSQL 19 only. New SQL may use `ON CONFLICT DO SELECT` and `RETURNING old/new`. Preserve insert-versus-duplicate signals when replacing `DO NOTHING`; duplicate-processing guards must still distinguish those cases.

For a large table such as `requests.requests`, add a named NOT NULL constraint without a validating scan under the initial exclusive lock, then validate separately:

```sql
ALTER TABLE requests.requests ADD CONSTRAINT example_required NOT NULL example_column NOT VALID;
-- Run validation separately so the initial exclusive lock has already been released.
ALTER TABLE requests.requests VALIDATE CONSTRAINT example_required;
```

Always spell out `STORED` on a generated column that will be indexed. PostgreSQL 19 defaults an unspecified generated column to virtual, which cannot be indexed.

Use `uuidv7()` for new database-owned UUID defaults where distributed identity is needed; otherwise prefer bigint identity keys. Do not rewrite provider/session UUIDs or existing applied migrations.

References: [INSERT](https://www.postgresql.org/docs/19/sql-insert.html), [ALTER TABLE](https://www.postgresql.org/docs/19/sql-altertable.html), [REPACK](https://www.postgresql.org/docs/19/sql-repack.html).
