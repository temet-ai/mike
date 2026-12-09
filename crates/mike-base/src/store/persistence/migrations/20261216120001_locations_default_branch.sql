-- #645: the branch git's refs/remotes/origin/HEAD names for a location's checkout. Empty
-- when the checkout has none.
SET LOCAL lock_timeout = '5s';
ALTER TABLE projects.locations ADD COLUMN default_branch text;
