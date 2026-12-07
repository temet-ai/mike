# Supply verdict pass

Read this when the supply-verdict pass writes no verdicts, or you are checking whether it is writing them.

Check the lease and the per-machine records **before** reading omit's log. Another machine can hold the lease while every pass it runs fails. omit then skips the work as `not_leader`, and it logs those skips only at debug, so its log at normal levels shows no sign of the problem. A quiet log on omit is not evidence that the pass is healthy or that it never ran. This happened with core-ssh/ha on 11-25.

1. See who holds the lease:

   ```sql
   select * from llm.worker_leases where role = 'supply_verdict';
   ```

2. Group the pass's decision records by machine:

   ```sql
   select machine_uuid, count(*)
   from decisions.records
   where point = 'supply_verdict'
   group by machine_uuid;
   ```

   If a column name does not match, inspect the table (`\d decisions.records`) and adapt the query. When the question is about a particular period, limit the rows to it using the table's timestamp column, so that older successful rows do not hide a current failure.

3. Resolve each `machine_uuid` to a name from `projects.machines`:

   ```sql
   select * from projects.machines;
   ```

4. Compare the lease holder with the records. If the holder is not omit, investigate the calls and logs on that machine. If you do need omit's log, turn to its debug level to see the `not_leader` skips; their absence at higher levels means nothing.

Lessons: 3315.
