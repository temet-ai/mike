-- Project state, stage B (#663): #627's stub delete again, now that no old writer makes stubs.
-- Same predicate, through the same function (20261209110006).
SET LOCAL lock_timeout = '5s';

SELECT projects.delete_path_stub_projects();
