Lessons behind the temet-flow skill for the `temet-proxy` project, each with its source turn.
<!-- mike-learning-generated:v1 -->

## [lesson:3749 rev:1] correction

Never close the temet-work session when wrapping up sessions: it does TemeT work that needs internet and network access, so it can't be restarted elsewhere. Close only sessions that are actually finished. If a TemeT driver run is unfinished, finish it or tell it to finish rather than closing it. In status updates on filed issues, lead with the actual work the operator wants done, not the list of edge-case issues.

Source: lesson 3749; turn 69407; stage long_term; source judge.

## [lesson:3900 rev:1] warning

Milestone planners edit each other's GitHub issue bodies at the same time, and `gh issue edit --body-file` replaces the whole body. Before you write a body, read its `updatedAt` again and write only if it hasn't changed. If it has, read the body again and apply your change to that version.

Source: lesson 3900; turn None; stage long_term; source harvester.
