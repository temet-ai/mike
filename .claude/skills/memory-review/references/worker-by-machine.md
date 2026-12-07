# Worker by machine

Read this when a mike worker other than the supply-verdict pass produces nothing or fails, or you are asked which machine runs a role.

Do not blame the worker itself (its code, prompt or model) until you know where it is running. A role can sit on another machine, such as core-ssh, whose calls all fail while the same calls from omit work fine. A test that succeeds on omit therefore does not clear the role, and a total across all machines can hide that one of them fails every time.

1. Find the lease for the worker's role:

   ```sql
   select * from llm.worker_leases where role = '<role>';
   ```

2. Break the role's decision records down by machine. `point` is the value that selects a decision point in `decisions.records` (`supply_verdict` for that pass); confirm the value for your worker rather than assuming it equals the role name.

   ```sql
   select distinct point from decisions.records;

   select machine_uuid, count(*)
   from decisions.records
   where point = '<point>'
   group by machine_uuid;
   ```

   Look at what the rows say as well as how many there are, so you can tell a machine whose calls fail from one that succeeds. If a column name does not match, inspect the table (`\d decisions.records`) and adapt.

3. Get machine names from `projects.machines`, so you report names and not bare ids:

   ```sql
   select * from projects.machines;
   ```

4. Follow the failure to the machine that holds the role. Its environment and its calls are what need explaining.

Lessons: 3316.
