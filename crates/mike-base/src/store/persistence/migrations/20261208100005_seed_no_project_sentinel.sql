-- Project state (#627): the "(no project)" sentinel is seeded once, so nothing has to
-- create a project row on the request path. Its id is read by path, never assumed.
INSERT INTO projects.projects (project_path, display_name)
VALUES ('(no project)', '(no project)')
ON CONFLICT (project_path) DO NOTHING;
